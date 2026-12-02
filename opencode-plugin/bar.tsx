/** @jsxImportSource @opentui/solid */
/**
 * bar — OpenCode v2 TUI plugin bridge.
 *
 * Collects live session state from OpenCode's TUI context, pipes it as JSON
 * (`{"product":"opencode",...}`) to `bar render`, and renders the ANSI output
 * in the configured TUI slot (default: `app`).
 *
 * Installed by `bar install --opencode`. Override the executable with
 * `BAR_BIN` or plugin options (`{ "bar": "/path/to/bar", "surface": "app" }`).
 */
import { Plugin, type Context } from "@opencode/plugin/tui"
import { TextAttributes } from "@opentui/core"
import { For, Show, createEffect, createSignal } from "solid-js"
import { spawn } from "node:child_process"

const DEFAULT_BAR: string = __BAR_BIN__
const DEFAULT_SURFACE = "app"
const DEFAULT_REFRESH_MS = 5_000
const THROTTLE_MS = 300
const TIMEOUT_MS = 3_000

const ANSI16: readonly string[] = [
  "#000000", "#cd3131", "#0dbc79", "#e5e510", "#2472c8", "#bc3fbc", "#11a8cd", "#e5e5e5",
  "#666666", "#f14c4c", "#23d18b", "#f5f543", "#3b8eea", "#d670d6", "#29b8db", "#ffffff",
]

function color256(n: number): string | undefined {
  if (!Number.isInteger(n) || n < 0 || n > 255) return undefined
  if (n < 16) return ANSI16[n]
  if (n >= 232) {
    const v = (8 + (n - 232) * 10).toString(16).padStart(2, "0")
    return `#${v}${v}${v}`
  }
  const idx = n - 16
  const steps = [0, 95, 135, 175, 215, 255]
  const r = steps[Math.floor(idx / 36)]
  const g = steps[Math.floor((idx % 36) / 6)]
  const b = steps[idx % 6]
  return `#${r.toString(16).padStart(2, "0")}${g.toString(16).padStart(2, "0")}${b.toString(16).padStart(2, "0")}`
}

function hexRgb(r: number, g: number, b: number): string | undefined {
  if ([r, g, b].some((v) => !Number.isInteger(v) || v < 0 || v > 255)) return undefined
  return `#${r.toString(16).padStart(2, "0")}${g.toString(16).padStart(2, "0")}${b.toString(16).padStart(2, "0")}`
}

interface Run {
  text: string
  fg?: string
  bg?: string
  attributes: number
  link?: { url: string }
}

interface StyleState {
  fg?: string
  bg?: string
  attributes: number
  link?: string
}

function applySgr(params: string, st: StyleState) {
  const nums = params === "" ? [0] : params.split(";").map((p) => (p === "" ? 0 : Number(p)))
  for (let i = 0; i < nums.length; i++) {
    const c = nums[i]
    if (c === 0) {
      st.fg = undefined
      st.bg = undefined
      st.attributes = TextAttributes.NONE
    } else if (c === 1) st.attributes |= TextAttributes.BOLD
    else if (c === 2) st.attributes |= TextAttributes.DIM
    else if (c === 3) st.attributes |= TextAttributes.ITALIC
    else if (c === 4) st.attributes |= TextAttributes.UNDERLINE
    else if (c === 22) st.attributes &= ~(TextAttributes.BOLD | TextAttributes.DIM)
    else if (c === 23) st.attributes &= ~TextAttributes.ITALIC
    else if (c === 24) st.attributes &= ~TextAttributes.UNDERLINE
    else if (c >= 30 && c <= 37) st.fg = ANSI16[c - 30]
    else if (c >= 90 && c <= 97) st.fg = ANSI16[8 + c - 90]
    else if (c === 39) st.fg = undefined
    else if (c >= 40 && c <= 47) st.bg = ANSI16[c - 40]
    else if (c >= 100 && c <= 107) st.bg = ANSI16[8 + c - 100]
    else if (c === 49) st.bg = undefined
    else if ((c === 38 || c === 48) && nums[i + 1] === 5 && i + 2 < nums.length) {
      const hex = color256(nums[i + 2])
      if (c === 38) st.fg = hex
      else st.bg = hex
      i += 2
    } else if ((c === 38 || c === 48) && nums[i + 1] === 2 && i + 4 < nums.length) {
      const hex = hexRgb(nums[i + 2], nums[i + 3], nums[i + 4])
      if (c === 38) st.fg = hex
      else st.bg = hex
      i += 4
    }
  }
}

/** Parses one ANSI line (SGR + OSC 8 hyperlinks) into styled runs. */
function parseAnsiLine(line: string): Run[] {
  const runs: Run[] = []
  const st: StyleState = { attributes: TextAttributes.NONE }
  const push = (text: string) => {
    if (!text) return
    runs.push({
      text,
      fg: st.fg,
      bg: st.bg,
      attributes: st.attributes,
      link: st.link ? { url: st.link } : undefined,
    })
  }
  let i = 0
  let plainStart = 0
  while (i < line.length) {
    if (line.charCodeAt(i) !== 0x1b) {
      i++
      continue
    }
    push(line.slice(plainStart, i))
    const next = line[i + 1]
    if (next === "[") {
      let j = i + 2
      while (j < line.length && (line.charCodeAt(j) < 0x40 || line.charCodeAt(j) > 0x7e)) j++
      if (j < line.length && line[j] === "m") applySgr(line.slice(i + 2, j), st)
      i = Math.min(j + 1, line.length)
      plainStart = i
    } else if (next === "]") {
      let j = i + 2
      while (j < line.length) {
        if (line.charCodeAt(j) === 0x07) {
          const body = line.slice(i + 2, j)
          if (body.startsWith("8;")) {
            const sep = body.indexOf(";", 2)
            const url = sep >= 0 ? body.slice(sep + 1) : ""
            st.link = url || undefined
          }
          i = j + 1
          break
        }
        if (line.charCodeAt(j) === 0x1b && line[j + 1] === "\\") {
          const body = line.slice(i + 2, j)
          if (body.startsWith("8;")) {
            const sep = body.indexOf(";", 2)
            const url = sep >= 0 ? body.slice(sep + 1) : ""
            st.link = url || undefined
          }
          i = j + 2
          break
        }
        j++
      }
      if (j >= line.length) i = line.length
      plainStart = i
    } else {
      i += 2
      plainStart = i
    }
  }
  push(line.slice(plainStart))
  return runs
}

interface TokenBag {
  input?: number
  output?: number
  reasoning?: number
  cache?: { read?: number; write?: number }
}

interface SessionLike {
  id?: string
  title?: string
  agent?: string
  cost?: number
  tokens?: TokenBag
  model?: { id?: string; providerID?: string }
  time?: { created?: number }
  location?: { directory?: string | null }
}

interface MessageLike {
  type?: string
  tokens?: TokenBag
  model?: { id?: string; providerID?: string }
}

interface ModelLike {
  id?: string
  name?: string
  providerID?: string
  limit?: { context?: number }
}

function buildPayload(context: Context, width: number | undefined): Record<string, unknown> {
  const route = context.ui.router.current()
  const sessionID = route.type === "session" ? route.sessionID : undefined
  const session = sessionID
    ? (context.data.session.get(sessionID) as SessionLike | undefined)
    : undefined

  const defaultDir = context.location?.directory ?? context.data.location.default()?.directory
  const cwd = session?.location?.directory ?? defaultDir ?? process.cwd()
  const projectDir = defaultDir ?? cwd

  const uiModel = context.ui.model.current()
  const messages = sessionID
    ? (context.data.session.message.list(sessionID) as MessageLike[] | undefined)
    : undefined
  let lastUsage: TokenBag | undefined
  let lastModel: { id?: string; providerID?: string } | undefined
  for (const m of messages ?? []) {
    if (m?.type !== "assistant" || !m.tokens) continue
    const used =
      (m.tokens.input ?? 0) +
      (m.tokens.cache?.read ?? 0) +
      (m.tokens.cache?.write ?? 0)
    if (used > 0) {
      lastUsage = m.tokens
      lastModel = m.model
    }
  }

  const modelID = uiModel?.modelID ?? lastModel?.id ?? session?.model?.id
  const providerID = uiModel?.providerID ?? lastModel?.providerID ?? session?.model?.providerID
  const location = context.location ?? context.data.location.default()
  let displayName = modelID
  let contextLimit: number | undefined
  if (modelID) {
    const models = (context.data.location.model.list(location) ?? []) as ModelLike[]
    const found = models.find(
      (m) => m?.id === modelID && (!providerID || m.providerID === providerID),
    )
    if (found?.name) displayName = found.name
    if (typeof found?.limit?.context === "number" && found.limit.context > 0) {
      contextLimit = found.limit.context
    }
  }

  const payload: Record<string, unknown> = {
    product: "opencode",
    cwd,
    workspace: { current_dir: cwd, project_dir: projectDir },
    version: context.app?.version,
  }
  if (sessionID) payload.session_id = sessionID
  if (session?.title) payload.title = session.title
  if (session?.agent) payload.agent = { name: session.agent }
  if (width && width > 0) payload.terminal_width = Math.floor(width)

  if (modelID || displayName) {
    const model: Record<string, unknown> = { id: modelID ?? displayName, display_name: displayName ?? modelID }
    if (uiModel?.variant) model.variant = uiModel.variant
    payload.model = model
  }

  if (lastUsage || session?.tokens || contextLimit) {
    const cw: Record<string, unknown> = {}
    if (contextLimit) cw.context_window_size = contextLimit
    if (typeof session?.tokens?.input === "number") cw.total_input_tokens = session.tokens.input
    if (typeof session?.tokens?.output === "number") cw.total_output_tokens = session.tokens.output
    if (lastUsage) {
      const inp = lastUsage.input ?? 0
      const cacheRead = lastUsage.cache?.read ?? 0
      const cacheWrite = lastUsage.cache?.write ?? 0
      cw.current_usage = {
        input_tokens: inp,
        cache_read_input_tokens: cacheRead,
        cache_creation_input_tokens: cacheWrite,
      }
      if (contextLimit) {
        cw.used_percentage = ((inp + cacheRead + cacheWrite) / contextLimit) * 100
      }
    }
    payload.context_window = cw
  }

  if (sessionID) {
    const costUsd = context.data.session.cost(sessionID)
    const created = session?.time?.created
    const cost: Record<string, unknown> = {}
    if (typeof costUsd === "number" && Number.isFinite(costUsd) && costUsd >= 0) {
      cost.total_usd = costUsd
    }
    if (typeof created === "number" && created > 0) {
      cost.total_duration_ms = Math.max(0, Date.now() - created)
    }
    if (Object.keys(cost).length > 0) payload.cost = cost

    const family = context.data.session.family(sessionID) ?? []
    const subagents: Array<{ name: string; role: string; status: string }> = []
    for (const childID of family) {
      if (childID === sessionID) continue
      if (context.data.session.status(childID) !== "running") continue
      const child = context.data.session.get(childID) as SessionLike | undefined
      subagents.push({
        name: child?.title ?? childID,
        role: child?.agent ?? "",
        status: "running",
      })
    }
    if (subagents.length > 0) payload.subagents = subagents
  }

  return payload
}

function runBar(bin: string, payload: Record<string, unknown>, columns: number | undefined): Promise<string> {
  return new Promise((resolve) => {
    try {
      const env: NodeJS.ProcessEnv = {
        ...process.env,
        FORCE_COLOR: "1",
        TERM: process.env.TERM && process.env.TERM !== "dumb" ? process.env.TERM : "xterm-256color",
      }
      delete env.NO_COLOR
      if (columns && columns > 0) env.COLUMNS = String(Math.floor(columns))
      const child = spawn(bin, ["render"], { env, stdio: ["pipe", "pipe", "ignore"] })
      let out = ""
      let settled = false
      const finish = (text: string) => {
        if (settled) return
        settled = true
        clearTimeout(killTimer)
        resolve(text)
      }
      const killTimer = setTimeout(() => {
        try {
          child.kill()
        } catch {}
        finish("")
      }, TIMEOUT_MS)
      child.stdout.setEncoding("utf8")
      child.stdout.on("data", (chunk: string) => {
        out += chunk
      })
      child.on("error", () => finish(""))
      child.on("close", () => finish(out))
      child.stdin.on("error", () => {})
      child.stdin.end(JSON.stringify(payload))
    } catch {
      resolve("")
    }
  })
}

export default Plugin.define({
  id: "bar",
  setup(context) {
    const bin =
      process.env.BAR_BIN ||
      (typeof context.options?.bar === "string" && context.options.bar) ||
      DEFAULT_BAR
    const surface =
      typeof context.options?.surface === "string" && context.options.surface
        ? context.options.surface
        : DEFAULT_SURFACE
    const refreshMs =
      typeof context.options?.refreshMs === "number" && context.options.refreshMs >= 500
        ? context.options.refreshMs
        : DEFAULT_REFRESH_MS

    const [rows, setRows] = createSignal<Run[][]>([])
    const [measuredWidth, setMeasuredWidth] = createSignal<number | undefined>(undefined)

    let disposed = false
    let running = false
    let dirty = false
    let throttleTimer: ReturnType<typeof setTimeout> | undefined
    let lastRun = 0

    const pad = surface === "app" ? { left: 2, right: 2, top: 0, bottom: 1 } : { left: 0, right: 0, top: 0, bottom: 0 }

    const effectiveWidth = (): number | undefined => {
      const m = measuredWidth()
      const base = m && m > 0 ? m : context.renderer?.width
      return base && base > 0 ? Math.max(1, base - pad.left - pad.right) : undefined
    }

    const execute = async () => {
      if (disposed) return
      if (running) {
        dirty = true
        return
      }
      running = true
      dirty = false
      lastRun = Date.now()
      try {
        const width = effectiveWidth()
        const payload = buildPayload(context, width)
        const raw = await runBar(bin, payload, width)
        if (!disposed) {
          const lines = raw
            .replace(/\r/g, "")
            .split("\n")
            .filter((l) => l.length > 0)
            .map(parseAnsiLine)
          setRows(lines)
        }
      } catch {
        // Keep last good output on transient errors.
      } finally {
        running = false
        if (dirty && !disposed) schedule()
      }
    }

    const schedule = () => {
      if (disposed) return
      const wait = Math.max(0, THROTTLE_MS - (Date.now() - lastRun))
      if (wait === 0 && !running) {
        void execute()
        return
      }
      if (throttleTimer) return
      throttleTimer = setTimeout(() => {
        throttleTimer = undefined
        void execute()
      }, wait)
    }

    const events = [
      "session.usage.updated",
      "session.model.selected",
      "session.step.ended",
      "session.step.failed",
      "session.execution.started",
      "session.execution.succeeded",
      "session.execution.failed",
      "session.execution.interrupted",
      "session.idle",
    ] as const
    const stops = events.map((ev) => context.data.on(ev, () => schedule()))
    const heartbeat = setInterval(() => schedule(), refreshMs)
    schedule()

    const releaseSlot = context.ui.slot({
      append: surface as "app",
      render: () => {
        createEffect(() => {
          context.ui.router.current()
          context.ui.model.current()
          schedule()
        })
        return (
          <Show when={rows().length > 0}>
            <box
              flexDirection="column"
              minWidth={0}
              minHeight={rows().length + pad.top + pad.bottom}
              paddingLeft={pad.left}
              paddingRight={pad.right}
              paddingTop={pad.top}
              paddingBottom={pad.bottom}
              onSizeChange={function (this: { width: number }) {
                const w = this.width
                if (w > 0 && w !== measuredWidth()) {
                  queueMicrotask(() => {
                    setMeasuredWidth(w)
                    schedule()
                  })
                }
              }}
            >
              <For each={rows()}>
                {(line) => (
                  <text wrapMode="none">
                    <For each={line}>
                      {(run) => (
                        <span
                          style={{
                            fg: run.fg,
                            bg: run.bg,
                            attributes: run.attributes,
                            link: run.link,
                          }}
                        >
                          {run.text}
                        </span>
                      )}
                    </For>
                  </text>
                )}
              </For>
            </box>
          </Show>
        )
      },
    })

    return () => {
      disposed = true
      clearInterval(heartbeat)
      if (throttleTimer) clearTimeout(throttleTimer)
      for (const stop of stops) stop()
      releaseSlot()
    }
  },
})
