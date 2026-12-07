import { Download, FolderOpen } from 'lucide-react'
import {
  Badge,
  Bar,
  Button,
  Chart,
  Count,
  Roll,
  Stage,
  Window,
  type Script,
} from '../../kit/index'
import './style.css'

interface State {
  captured: boolean
  bridgePulse: boolean
  windowOpen: boolean
  phase: 'idle' | 'probing' | 'active' | 'done'
  speed: number
  pct: number
  segs: number[]
  chart: number[]
}

const CHART_START = [4, 12, 26, 38, 52, 48, 64]
const CHART_MID = [12, 28, 46, 62, 74, 82, 91]
const CHART_PEAK = [24, 44, 68, 86, 94, 89, 96]
const CHART_END = [32, 58, 82, 94, 88, 72, 46]

const INITIAL: State = {
  captured: false,
  bridgePulse: false,
  windowOpen: false,
  phase: 'idle',
  speed: 0,
  pct: 0,
  segs: [0, 0, 0, 0, 0, 0, 0, 0],
  chart: CHART_START,
}

const POSTER: State = {
  captured: true,
  bridgePulse: false,
  windowOpen: true,
  phase: 'done',
  speed: 18.4,
  pct: 100,
  segs: [100, 100, 100, 100, 100, 100, 100, 100],
  chart: CHART_PEAK,
}

const script: Script<State> = async (a) => {
  // Beat 1: Move to the browser Download button and click
  await a.wait(500)
  await a.move('dl-btn')
  await a.click('dl-btn')

  // Beat 2: Browser Capture -> cursor clears to quiet margin, Posthaze opens
  a.set({ bridgePulse: true, captured: true })
  a.move({ x: 90, y: 260 })
  await a.wait(180)
  a.set({
    windowOpen: true,
    phase: 'probing',
    segs: [8, 12, 6, 10, 8, 4, 12, 10],
    chart: CHART_START,
  })
  await a.wait(550)

  // Beat 3: 8 parallel workers accelerate
  a.set({
    bridgePulse: false,
    phase: 'active',
    speed: 14.2,
    pct: 48,
    segs: [62, 58, 64, 55, 60, 28, 66, 61],
    chart: CHART_MID,
  })
  await a.wait(1100)

  // Beat 4: Work-stealing finishes the lagging segment (seg 6 catches up)
  a.set({
    speed: 18.4,
    pct: 89,
    segs: [100, 100, 100, 96, 100, 72, 100, 100],
    chart: CHART_PEAK,
  })
  await a.wait(1000)

  // Beat 5: Completion & Integrity verification (Payoff)
  a.set({
    pct: 100,
    segs: [100, 100, 100, 100, 100, 100, 100, 100],
    chart: CHART_END,
  })
  await a.wait(320)
  a.set({ phase: 'done' })
  a.mark('payoff')

  // Hold payoff so viewer reads the completed state
  await a.wait(2200)

  // Beat 6: Clean exit back to browser & return cursor to start for seamless loop
  a.set({ windowOpen: false, captured: false })
  await a.move({ x: 260, y: 160 })
  await a.wait(300)
  a.snap(INITIAL)
  await a.wait(300)
}

export default function PosthazeDownloadDemo() {
  return (
    <Stage
      width={760}
      height={440}
      compact={{ below: 560, width: 358, height: 340 }}
      initial={INITIAL}
      poster={POSTER}
      script={script}
      theme="dark"
      palette="accent"
      fidelity="standard"
      tokens={{
        '--ss-accent': '#E58A35',
        '--ss-accent-ink': '#141416',
      }}
      cursor={{
        at: { x: 260, y: 160 },
        style: 'arrow',
        ripple: true,
      }}
      className="ph-stage"
    >
      {(s, _rect, layout) => {
        const isCompact = layout === 'compact'
        const statusLabel =
          s.phase === 'done'
            ? 'DONE'
            : s.phase === 'active'
              ? 'ACTIVE'
              : s.phase === 'probing'
                ? 'PROBING'
                : 'READY'

        return (
          <div className="ph-scene" data-layout={layout}>
            {/* Layer 1: Windows Browser */}
            <Window
              url="antigravity.google/download"
              urlShape="pill"
              nav
              receded={s.captured}
              className="ph-browser"
              toolbar={
                <div
                  className="ph-bridge-pill"
                  data-pulse={s.bridgePulse || undefined}
                >
                  <span className="ph-bridge-dot" />
                  <span className="ph-bridge-text">UI online</span>
                </div>
              }
              body={{ className: 'ph-browser-body' }}
            >
              <div className="ph-web-card">
                <div className="ph-web-meta">
                  <div className="ph-web-title">Antigravity for Windows</div>
                  <div className="ph-web-sub">
                    Antigravity-x64.exe · 165.2 MiB
                  </div>
                </div>
                <Button
                  variant="primary"
                  size={isCompact ? 'medium' : 'large'}
                  data-target="dl-btn"
                  icon={<Download size={14} />}
                >
                  {s.captured ? 'Captured' : 'Download'}
                </Button>
              </div>
              <div className="ph-web-filler">
                <div className="ph-web-filler-row">
                  <Bar w={36} />
                  <Bar w={78} />
                  <Bar w={64} />
                </div>
                <div className="ph-web-filler-row">
                  <Bar w={28} />
                  <Bar w={70} />
                  <Bar w={52} />
                </div>
              </div>
            </Window>

            {/* Layer 2: Posthaze Download Progress Window (Mica Dark) */}
            <div
              className="ph-progress-wrap"
              data-open={s.windowOpen || undefined}
              aria-hidden={!s.windowOpen}
            >
              <Window
                title={isCompact ? 'POSTHAZE' : 'POSTHAZE · DOWNLOAD PROGRESS'}
                lights="grey"
                toolbar={<span className="ph-win-ver ph-mono">v0.3.1</span>}
                className="ph-progress-win"
                body={{ className: 'ph-progress-body' }}
              >
                {/* File Header */}
                <div className="ph-file-row">
                  <div className="ph-file-name">Antigravity-x64.exe</div>
                  <div className="ph-badge-slot">
                    <Badge
                      tone={
                        s.phase === 'done'
                          ? 'success'
                          : s.phase === 'active'
                            ? 'accent'
                            : 'neutral'
                      }
                      dot
                    >
                      <Roll>{statusLabel}</Roll>
                    </Badge>
                  </div>
                </div>

                {/* 3-Column Metrics Strip */}
                <div className="ph-metrics">
                  <div className="ph-metric">
                    <div className="ph-metric-label">SIZE</div>
                    <div className="ph-metric-val">165.2 MiB</div>
                  </div>
                  <div className="ph-metric">
                    <div className="ph-metric-label">SPEED</div>
                    <div className="ph-metric-val ph-mono">
                      <Count
                        value={s.speed}
                        format={(n) => `${n.toFixed(1)} MiB/s`}
                      />
                    </div>
                  </div>
                  <div className="ph-metric">
                    <div className="ph-metric-label">WORKERS</div>
                    <div className="ph-metric-val">
                      <Roll>
                        {s.phase === 'done' ? 'SHA-256 OK' : '8 active · 8 segs'}
                      </Roll>
                    </div>
                  </div>
                </div>

                {/* 8-Segment Byte-Map Ruler */}
                <div className="ph-ruler-box">
                  <div className="ph-ruler-scale">
                    <span>SEGMENTS (8)</span>
                    <span className="ph-mono">165.2 MiB</span>
                  </div>
                  <div className="ph-segs">
                    {s.segs.map((pct, i) => (
                      <div key={i} className="ph-seg-track">
                        <div
                          className="ph-seg-fill"
                          data-done={pct >= 100 || undefined}
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                    ))}
                  </div>
                  <div className="ph-ruler-foot">
                    <div className="ph-legend">
                      <span className="ph-swatch ph-swatch-disk" />
                      <span>Disk Checkpoint</span>
                    </div>
                    <div className="ph-pct ph-mono">
                      <Count value={s.pct} format={(n) => `${Math.round(n)}%`} />
                    </div>
                  </div>
                </div>

                {/* Live Throughput Chart */}
                <div className="ph-chart-box">
                  <div className="ph-chart-head">
                    <div className="ph-chart-title">
                      <span className="ph-dot-live" />
                      <span>LIVE THROUGHPUT</span>
                    </div>
                    <div className="ph-chart-peak ph-mono">PEAK 18.4 MiB/s</div>
                  </div>
                  <Chart
                    kind="line"
                    data={s.chart}
                    width={isCompact ? 274 : 516}
                    height={isCompact ? 42 : 60}
                    area
                    dot
                    max={100}
                    show={s.windowOpen}
                    className="ph-chart"
                  />
                </div>

                {/* Footer Action */}
                <div className="ph-footer">
                  <div className="ph-verify">
                    <Roll>
                      {s.phase === 'done'
                        ? 'SHA-256 Integrity verified'
                        : 'SQLite WAL checkpointing'}
                    </Roll>
                  </div>
                  <Button
                    variant={s.phase === 'done' ? 'primary' : 'secondary'}
                    size="small"
                    icon={
                      s.phase === 'done' ? <FolderOpen size={14} /> : undefined
                    }
                  >
                    {s.phase === 'done' ? 'Open Folder' : 'Pause'}
                  </Button>
                </div>
              </Window>
            </div>
          </div>
        )
      }}
    </Stage>
  )
}
