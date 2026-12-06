mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

use common::{MockResponse, parse_byte_range, spawn_mock_server};
use posthaze_engine::{DownloadEngine, DownloadRequest, DownloadState};

#[tokio::test]
async fn persisted_speed_limit_round_trips_and_survives_pause_resume() {
    let payload: Vec<u8> = (0..256 * 1024).map(|i| (i % 251) as u8).collect();
    let expected_hash = blake3::hash(&payload);
    let payload_srv = Arc::new(payload);

    let base_url = spawn_mock_server(move |method, path, range_header| {
        if path != "/file.bin" {
            return MockResponse {
                status: "404 Not Found",
                headers: vec![("Content-Length".into(), "0".into())],
                body: Vec::new(),
            };
        }
        if method == "HEAD" {
            return MockResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Length".into(), payload_srv.len().to_string()),
                    ("Accept-Ranges".into(), "bytes".into()),
                ],
                body: Vec::new(),
            };
        }
        if let Some((start, end)) = range_header
            .map(|h| parse_byte_range(h, payload_srv.len()))
        {
            let slice = payload_srv[start..=end].to_vec();
            return MockResponse {
                status: "206 Partial Content",
                headers: vec![
                    ("Content-Length".into(), slice.len().to_string()),
                    (
                        "Content-Range".into(),
                        format!("bytes {start}-{end}/{}", payload_srv.len()),
                    ),
                ],
                body: slice,
            };
        }
        MockResponse {
            status: "200 OK",
            headers: vec![("Content-Length".into(), payload_srv.len().to_string())],
            body: payload_srv.as_ref().clone(),
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("state.db");
    let engine = DownloadEngine::open(&db_path).await.unwrap();

    let mut req = DownloadRequest::new(format!("{base_url}/file.bin"), dir.path());
    req.max_workers = 2;
    req.speed_limit_kib = 64;

    let id = engine.enqueue_paused(req).await.unwrap();
    let rec = engine.get_download(&id).await.unwrap().unwrap();
    assert_eq!(rec.state, DownloadState::Paused);
    assert_eq!(rec.speed_limit_kib, 64);

    engine.set_download_speed_limit(&id, 128).await.unwrap();
    let rec = engine.get_download(&id).await.unwrap().unwrap();
    assert_eq!(rec.speed_limit_kib, 128);

    let mut handle = engine.resume(&id).await.unwrap();
    let outcome = handle.wait().await.unwrap();
    assert_eq!(
        blake3::hash(&std::fs::read(&outcome.final_path).unwrap()),
        expected_hash
    );

    let rec = engine.get_download(&id).await.unwrap().unwrap();
    assert_eq!(rec.state, DownloadState::Completed);
    assert_eq!(rec.speed_limit_kib, 128);
}

#[tokio::test]
async fn per_download_limit_throttles_independently_of_concurrent_downloads() {
    let payload: Vec<u8> = (0..192 * 1024).map(|i| (i % 241) as u8).collect();
    let expected_hash = blake3::hash(&payload);
    let payload_srv = Arc::new(payload);

    let base_url = spawn_mock_server(move |method, path, range_header| {
        if path != "/a.bin" && path != "/b.bin" {
            return MockResponse {
                status: "404 Not Found",
                headers: vec![("Content-Length".into(), "0".into())],
                body: Vec::new(),
            };
        }
        if method == "HEAD" {
            return MockResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Length".into(), payload_srv.len().to_string()),
                    ("Accept-Ranges".into(), "bytes".into()),
                ],
                body: Vec::new(),
            };
        }
        if let Some((start, end)) = range_header
            .map(|h| parse_byte_range(h, payload_srv.len()))
        {
            let slice = payload_srv[start..=end].to_vec();
            return MockResponse {
                status: "206 Partial Content",
                headers: vec![
                    ("Content-Length".into(), slice.len().to_string()),
                    (
                        "Content-Range".into(),
                        format!("bytes {start}-{end}/{}", payload_srv.len()),
                    ),
                ],
                body: slice,
            };
        }
        MockResponse {
            status: "200 OK",
            headers: vec![("Content-Length".into(), payload_srv.len().to_string())],
            body: payload_srv.as_ref().clone(),
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let engine = DownloadEngine::open(dir.path().join("state.db")).await.unwrap();

    let mut req_a = DownloadRequest::new(format!("{base_url}/a.bin"), dir.path());
    req_a.max_workers = 2;
    req_a.speed_limit_kib = 64;

    let mut req_b = DownloadRequest::new(format!("{base_url}/b.bin"), dir.path());
    req_b.max_workers = 2;
    req_b.speed_limit_kib = 0;

    let start = Instant::now();
    let mut handle_a = engine.start(req_a).await.unwrap();
    let mut handle_b = engine.start(req_b).await.unwrap();

    let (res_b, elapsed_b) = {
        let out = handle_b.wait().await.unwrap();
        (out, start.elapsed())
    };
    let (res_a, elapsed_a) = {
        let out = handle_a.wait().await.unwrap();
        (out, start.elapsed())
    };

    assert_eq!(
        blake3::hash(&std::fs::read(&res_a.final_path).unwrap()),
        expected_hash
    );
    assert_eq!(
        blake3::hash(&std::fs::read(&res_b.final_path).unwrap()),
        expected_hash
    );
    assert!(
        elapsed_a >= Duration::from_millis(1500),
        "expected throttled download A (192 KiB @ 64 KiB/s) to take >= 1.5s, got {elapsed_a:?}"
    );
    assert!(
        elapsed_b < Duration::from_millis(1200),
        "expected unthrottled download B to finish quickly without interference, got {elapsed_b:?}"
    );
}

#[tokio::test]
async fn live_speed_limit_update_while_active_applies_without_interrupting_segments() {
    let payload: Vec<u8> = (0..256 * 1024).map(|i| (i % 239) as u8).collect();
    let expected_hash = blake3::hash(&payload);
    let payload_srv = Arc::new(payload);

    let base_url = spawn_mock_server(move |method, path, range_header| {
        if path != "/live.bin" {
            return MockResponse {
                status: "404 Not Found",
                headers: vec![("Content-Length".into(), "0".into())],
                body: Vec::new(),
            };
        }
        if method == "HEAD" {
            return MockResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Length".into(), payload_srv.len().to_string()),
                    ("Accept-Ranges".into(), "bytes".into()),
                ],
                body: Vec::new(),
            };
        }
        if let Some((start, end)) = range_header
            .map(|h| parse_byte_range(h, payload_srv.len()))
        {
            let slice = payload_srv[start..=end].to_vec();
            return MockResponse {
                status: "206 Partial Content",
                headers: vec![
                    ("Content-Length".into(), slice.len().to_string()),
                    (
                        "Content-Range".into(),
                        format!("bytes {start}-{end}/{}", payload_srv.len()),
                    ),
                ],
                body: slice,
            };
        }
        MockResponse {
            status: "200 OK",
            headers: vec![("Content-Length".into(), payload_srv.len().to_string())],
            body: payload_srv.as_ref().clone(),
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let engine = DownloadEngine::open(dir.path().join("state.db")).await.unwrap();

    let mut req = DownloadRequest::new(format!("{base_url}/live.bin"), dir.path());
    req.max_workers = 2;
    req.speed_limit_kib = 32; // Would take ~8s if not lifted.

    let start = Instant::now();
    let mut handle = engine.start(req).await.unwrap();
    let id = handle.id().clone();
    let mut progress_rx = handle.subscribe();

    // Wait until Active transfer has made progress.
    loop {
        if progress_rx.borrow().bytes_downloaded > 0 {
            break;
        }
        if progress_rx.changed().await.is_err() {
            break;
        }
    }

    // Lift the per-download speed limit live while Active.
    assert!(
        progress_rx.borrow().bytes_downloaded < 256 * 1024,
        "expected download to still be in-flight when lifting speed limit"
    );
    engine.set_download_speed_limit(&id, 0).await.unwrap();

    let outcome = handle.wait().await.unwrap();
    let elapsed = start.elapsed();

    assert_eq!(
        blake3::hash(&std::fs::read(&outcome.final_path).unwrap()),
        expected_hash
    );
    assert!(
        elapsed < Duration::from_secs(4),
        "expected lifting speed limit live to finish well under 4s, got {elapsed:?}"
    );
    let rec = engine.get_download(&id).await.unwrap().unwrap();
    assert_eq!(rec.speed_limit_kib, 0);
}

#[tokio::test]
async fn composes_global_and_per_download_limiters_using_minimum() {
    let payload: Vec<u8> = (0..128 * 1024).map(|i| (i % 233) as u8).collect();
    let expected_hash = blake3::hash(&payload);
    let payload_srv = Arc::new(payload);

    let base_url = spawn_mock_server(move |method, path, _| {
        if path != "/global-min.bin" {
            return MockResponse {
                status: "404 Not Found",
                headers: vec![("Content-Length".into(), "0".into())],
                body: Vec::new(),
            };
        }
        if method == "HEAD" {
            return MockResponse {
                status: "200 OK",
                headers: vec![("Content-Length".into(), payload_srv.len().to_string())],
                body: Vec::new(),
            };
        }
        MockResponse {
            status: "200 OK",
            headers: vec![("Content-Length".into(), payload_srv.len().to_string())],
            body: payload_srv.as_ref().clone(),
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let engine = DownloadEngine::open(dir.path().join("state.db")).await.unwrap();
    let mut settings = engine.get_settings().await.unwrap();
    settings.download_speed_limit_kib = 64;
    engine.update_settings(settings).await.unwrap();

    let mut req = DownloadRequest::new(format!("{base_url}/global-min.bin"), dir.path());
    req.max_workers = 1;
    req.speed_limit_kib = 512; // Higher than global 64 KiB/s -> effective cap is 64 KiB/s.

    let start = Instant::now();
    let mut handle = engine.start(req).await.unwrap();
    let outcome = handle.wait().await.unwrap();
    let elapsed = start.elapsed();

    assert_eq!(
        blake3::hash(&std::fs::read(&outcome.final_path).unwrap()),
        expected_hash
    );
    assert!(
        elapsed >= Duration::from_millis(1200),
        "expected min(64, 512) = 64 KiB/s on single-stream 128 KiB to take >= 1.2s, got {elapsed:?}"
    );
}

#[tokio::test]
async fn paused_download_resumes_with_persisted_speed_limit_enforced() {
    let payload: Vec<u8> = (0..192 * 1024).map(|i| (i % 229) as u8).collect();
    let expected_hash = blake3::hash(&payload);
    let payload_srv = Arc::new(payload);

    let base_url = spawn_mock_server(move |method, path, range_header| {
        if path != "/pause-resume.bin" {
            return MockResponse {
                status: "404 Not Found",
                headers: vec![("Content-Length".into(), "0".into())],
                body: Vec::new(),
            };
        }
        if method == "HEAD" {
            return MockResponse {
                status: "200 OK",
                headers: vec![
                    ("Content-Length".into(), payload_srv.len().to_string()),
                    ("Accept-Ranges".into(), "bytes".into()),
                ],
                body: Vec::new(),
            };
        }
        if let Some((start, end)) = range_header
            .map(|h| parse_byte_range(h, payload_srv.len()))
        {
            let slice = payload_srv[start..=end].to_vec();
            return MockResponse {
                status: "206 Partial Content",
                headers: vec![
                    ("Content-Length".into(), slice.len().to_string()),
                    (
                        "Content-Range".into(),
                        format!("bytes {start}-{end}/{}", payload_srv.len()),
                    ),
                ],
                body: slice,
            };
        }
        MockResponse {
            status: "200 OK",
            headers: vec![("Content-Length".into(), payload_srv.len().to_string())],
            body: payload_srv.as_ref().clone(),
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let engine = DownloadEngine::open(dir.path().join("state.db")).await.unwrap();

    let mut req = DownloadRequest::new(format!("{base_url}/pause-resume.bin"), dir.path());
    req.max_workers = 2;
    req.speed_limit_kib = 64;

    let id = engine.enqueue_paused(req).await.unwrap();
    assert_eq!(engine.get_download(&id).await.unwrap().unwrap().speed_limit_kib, 64);

    let resume_start = Instant::now();
    let mut handle = engine.resume(&id).await.unwrap();
    let outcome = handle.wait().await.unwrap();
    let elapsed = resume_start.elapsed();

    assert_eq!(
        blake3::hash(&std::fs::read(&outcome.final_path).unwrap()),
        expected_hash
    );
    assert!(
        elapsed >= Duration::from_millis(1500),
        "expected resumed download with persisted 64 KiB/s limit to take >= 1.5s, got {elapsed:?}"
    );
    assert_eq!(engine.get_download(&id).await.unwrap().unwrap().speed_limit_kib, 64);
}
