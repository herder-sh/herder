// Mockup of the personal agent's status line and voice capsule (docs/specs/personal-agent.md,
// "Decided in P39.20"). Made-up data; not built into any app. Open it with
// `herder artifact preview docs/mockups/agent-line.tsx`.
import React, { createContext, useContext, useEffect, useLayoutEffect, useRef, useState } from "react"
import {
  Archive, ArrowRight, ArrowUp, ArrowUpDown, BatteryFull, Bell, Blocks, Bot, Camera, Check, ChevronDown, ChevronRight, ChevronLeft, Circle,
  CircleAlert, CircleCheck, CircleDashed, CircleHelp, CircleMinus, CirclePlus, CircleUser, Command, Ellipsis, Flashlight, Folder, Globe, Info, Keyboard, Layers, ListChecks,
  Lock, Maximize2, MessageCircle, MessageSquareText, Mic, MicOff, Monitor, Moon, MousePointerClick, Music, PanelLeft, PanelRight, Plane, Plus, Bluetooth,
  Search, Settings, Smartphone, SquarePen, SquareTerminal, Sun, Timer, TriangleAlert, Undo2, Volume2, Wifi, Workflow, X,
} from "lucide-react"

const KEY = ["⌃", "⇧", "⌘", "Space"]

/* ---------- theme of the mockups: herder's own tokens (Theme.swift) ---------- */
const DARK = { cv: "#161616", pn: "#1c1c1c", cd: "#262626", sh: "#2a2a2a", rs: "#3a3a3a", st: "#363636", ss: "#474747", tx: "#ececec", sc: "#a3a3a3", tr: "#8a8a8a", ac: "#0a84ff", as: "#1b2a3d", ab: "#2f5a8c", at: "#ff9f0a", ok: "#30d158", er: "#ff453a", bb: "#2c2c2e", id: "#6a6a6a", hd: "#162029", wa: "#26324a", wb: "#4a3557", gl: "rgba(38,38,40,.94)", fl: "0 12px 40px rgba(0,0,0,.55)" }
const LIGHT = { cv: "#f2f2f7", pn: "#e8e8ed", cd: "#ffffff", sh: "#f2f2f7", rs: "#e0e0e6", st: "#dcdce2", ss: "#c9c9ce", tx: "#1d1d1f", sc: "#5f5f64", tr: "#77777c", ac: "#007aff", as: "#e8f1fe", ab: "#99c2ff", at: "#b35c00", ok: "#248a3d", er: "#d70015", bb: "#e3e3e6", id: "#a9a9ae", hd: "#e1e8f6", wa: "#a9c4e6", wb: "#e3c7d6", gl: "rgba(252,252,254,.96)", fl: "0 12px 40px rgba(0,0,0,.22)" }
const vars = (d: boolean) => Object.fromEntries(Object.entries(d ? DARK : LIGHT).map(([k, v]) => ["--" + k, v])) as any
const Look = createContext<{ dark: boolean; set: (d: boolean) => void }>({ dark: true, set: () => {} })
const cx = (...a: any[]) => a.filter(Boolean).join(" ")

/* ---------- a drawing at a fixed size, scaled to the room it has ---------- */
function useWidth() {
  const ref = useRef<HTMLDivElement>(null)
  const [w, setW] = useState(0)
  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    const o = new ResizeObserver(() => { if (el.clientWidth) setW(el.clientWidth) })
    o.observe(el); setW(el.clientWidth)
    return () => o.disconnect()
  }, [])
  return [ref, w] as const
}
type Box = { x: number; y: number; w: number; h: number }
function View({ w, h, box, width, children, round = 12 }: any) {
  const b: Box = box ?? { x: 0, y: 0, w, h }
  const s = width / b.w
  const { dark } = useContext(Look)
  return (
    <div style={{ width, height: b.h * s, borderRadius: round, ...vars(dark) }} className="relative overflow-hidden ring-1 ring-black/15 dark:ring-white/15">
      <div style={{ width: w, height: h, transform: `scale(${s}) translate(${-b.x}px,${-b.y}px)`, transformOrigin: "0 0", fontFamily: "-apple-system,BlinkMacSystemFont,'SF Pro Text',Inter,system-ui,sans-serif" }}
        className="absolute left-0 top-0 text-[13px] leading-[1.4] text-[color:var(--tx)]">{children}</div>
    </div>
  )
}
/** On a phone: the whole screen small, then a readable close-up of the part that matters. */
function Stage({ w, h, focus, children }: any) {
  const [ref, width] = useWidth()
  const small = width > 0 && width < 640 && focus
  return (
    <div ref={ref} className="min-w-0">
      {width > 0 && <View w={w} h={h} width={width}>{children}</View>}
      {small && <>
        <p className="mb-1.5 mt-3 text-xs text-muted-foreground">Close-up of the same screen</p>
        <View w={w} h={h} box={focus} width={width}>{children}</View>
      </>}
    </div>
  )
}
function PhoneStage({ children, max = 290 }: any) {
  const [ref, width] = useWidth()
  return <div ref={ref} className="flex min-w-0 justify-center">{width > 0 && <View w={390} h={844} width={Math.min(width, max)} round={Math.min(width, max) * 0.13}>{children}</View>}</div>
}

/* ---------- small parts ---------- */
type Q = "quiet" | "news" | "needs"
function Mark({ size = 32, q = "quiet", ring }: { size?: number; q?: Q; ring?: boolean }) {
  return (
    <span className="relative inline-grid shrink-0 place-items-center rounded-full bg-[color:var(--ac)] font-bold text-white" style={{ width: size, height: size, fontSize: size * 0.48, boxShadow: ring ? "0 0 0 6px color-mix(in srgb,var(--ac) 28%,transparent)" : undefined }}>
      C
      {q === "needs" && <span className="absolute grid place-items-center rounded-full bg-[color:var(--at)] font-bold text-black" style={{ width: size * 0.46, height: size * 0.46, right: -size * 0.12, bottom: -size * 0.1, fontSize: size * 0.32, boxShadow: "0 0 0 2px var(--cv)" }}>!</span>}
      {q === "news" && <span className="absolute rounded-full bg-[color:var(--tx)]" style={{ width: size * 0.28, height: size * 0.28, right: -size * 0.03, top: -size * 0.03, boxShadow: "0 0 0 2px var(--cv)" }} />}
    </span>
  )
}
const Wave = ({ n = 16, h = 22, color = "var(--ac)" }: any) => (
  <span className="inline-flex shrink-0 items-center gap-[2px]" style={{ height: h }}>
    {Array.from({ length: n }, (_, i) => <span key={i} className="w-[2.5px] animate-pulse rounded-full motion-reduce:animate-none" style={{ background: color, height: h * (0.25 + 0.75 * Math.abs(Math.sin(i * 1.7 + 0.6))), animationDelay: `${(i % 5) * 140}ms`, animationDuration: "900ms" }} />)}
  </span>
)
const Cap = ({ children }: any) => <kbd className="rounded-[5px] border border-[color:var(--ss)] bg-[color:var(--cd)] px-1.5 py-px font-sans text-[11px] text-[color:var(--sc)]">{children}</kbd>
const Btn = ({ children, main, onClick, big }: any) => (
  <button onClick={onClick} className={cx("inline-flex items-center gap-1.5 whitespace-nowrap rounded-[7px] font-medium", big ? "h-11 px-4 text-[16px]" : "h-7 px-3 text-[13px]", main ? "bg-[color:var(--ac)] text-white" : "border border-[color:var(--ss)] bg-[color:var(--cd)] text-[color:var(--tx)]")}>{children}</button>
)

/* ---------- made-up data ---------- */
const ROWS = [
  { s: "run", t: "Speed up the search page", p: "storefront · Running the search tests", a: "2m" },
  { s: "ask", t: "Retry failed uploads", p: "atlas · Asks: three tries or five?", a: "6m" },
  { s: "run", t: "Export trips as a file", p: "pocket · Writing the export screen", a: "9m" },
  { s: "idle", t: "Add a dark theme", p: "storefront · Ready to try", a: "1h" },
  { s: "idle", t: "Tidy the settings page", p: "pocket · The change is on its branch", a: "3h" },
]
const NEWS = "The sign-in fix is merged."
const ASK = "Release notes for 2.4 are ready. Publish them now?"
const SAID = "Tell the upload session to try three times, not five, and let me know when it is merged"
const ANSWER = "Done. Retry failed uploads now tries three times. I will tell you when it is merged."
const glyph = (s: string, z = 13) => s === "run" ? <span className="grid place-items-center rounded-full bg-[color:var(--as)]" style={{ width: z, height: z }}><span className="size-[7px] rounded-full bg-[color:var(--ac)]" /></span>
  : s === "ask" ? <span className="grid place-items-center rounded-full bg-[color:var(--at)] text-[9px] font-bold text-black" style={{ width: z, height: z }}>!</span>
  : <span className="block shrink-0 rounded-full border-[1.5px] border-[color:var(--id)]" style={{ width: z, height: z }} />

/* ---------- the agent's chat ---------- */
const Me = ({ children }: any) => <div className="ml-10 self-end rounded-[16px] bg-[color:var(--bb)] px-3.5 py-2">{children}</div>
function Question({ big }: any) {
  return (
    <div className="rounded-[10px] border border-[color:var(--st)] bg-[color:var(--cd)] p-3">
      <div className="mb-1 flex items-center gap-1.5 font-semibold"><CircleHelp className={cx("text-[color:var(--at)]", big ? "size-5" : "size-4")} />Question<span className="ml-auto text-[0.85em] font-normal text-[color:var(--tr)]">Waiting for you</span></div>
      <div className="mb-2.5">{ASK}</div>
      <div className="flex gap-2"><Btn main big={big}>Publish</Btn><Btn big={big}>Wait</Btn></div>
    </div>
  )
}
function Composer({ hint = "Message Collie", big, chip, onChip }: any) {
  return (
    <div className="rounded-[18px] border border-[color:var(--ss)] bg-[color:var(--cd)] p-2.5">
      {chip && <button onClick={onChip} className="mb-2 inline-flex max-w-full items-center gap-1.5 rounded-[6px] bg-[color:var(--as)] px-2 py-0.5 text-[0.88em] text-[color:var(--tx)]"><Layers className="size-3.5 shrink-0 text-[color:var(--ac)]" /><span className="truncate">About: {chip}</span><X className="size-3 shrink-0 text-[color:var(--sc)]" /></button>}
      <div className="flex items-center gap-2 text-[color:var(--tr)]">
        <Plus className={big ? "size-6" : "size-4"} /><span className="min-w-0 flex-1 truncate">{hint}</span>
        <Mic className={big ? "size-6" : "size-4"} />
        <span className={cx("grid place-items-center rounded-full bg-[color:var(--rs)]", big ? "size-9" : "size-7")}><ArrowUp className="size-4" /></span>
      </div>
    </div>
  )
}
function Chat({ q = "quiet", chip, onChip, onClose, big, bare, pad = "p-3.5" }: any) {
  return (
    <div className="flex h-full flex-col">
      {!bare && <div className={cx("flex items-center gap-2.5 border-b border-[color:var(--ab)] bg-[color:var(--hd)]", big ? "px-4 py-3" : "px-3.5 py-2.5")}>
        <Mark size={big ? 34 : 28} q={q === "needs" ? "needs" : "quiet"} />
        <div className="min-w-0"><div className="text-[1.12em] font-bold leading-tight">Collie</div><div className="text-[0.87em] text-[color:var(--sc)]">{q === "needs" ? <span className="text-[color:var(--at)]">Needs you</span> : "Your agent"} · All machines</div></div>
        <span className="ml-auto flex items-center gap-1 text-[color:var(--sc)]">
          <span className="p-1" title="Open in full"><Maximize2 className={big ? "size-5" : "size-4"} /></span>
          <button onClick={onClose} aria-label="Close the chat" className="rounded p-1"><X className={big ? "size-6" : "size-[18px]"} /></button>
        </span>
      </div>}
      <div className={cx("flex min-h-0 flex-1 flex-col justify-end gap-3.5 overflow-hidden", pad)}>
        <Me>The sign-in button does nothing on small screens. Can you get it fixed?</Me>
        <div>I started a helper on it. I will tell you when it is merged.</div>
        <div><div className="mb-1 flex items-center gap-1 text-[0.9em] text-[color:var(--tr)]">Sign-in helper finished<ChevronRight className="size-3.5" /></div>It is fixed and merged. The button works on every screen size now.</div>
        {chip && <><Me>Is this one nearly done?</Me><div>Nearly. {chip} has two tests left. I will tell you when it is merged.</div></>}
        {q === "needs" && <Question big={big} />}
      </div>
      <div className={cx(pad, "!pt-0")}><Composer big={big} chip={chip} onChip={onChip} hint={q === "needs" ? "Or type your own answer" : undefined} /></div>
    </div>
  )
}

/* ---------- herder's window on the Mac, 1200 x 740 ---------- */
type PageId = "sessions" | "session" | "hub"
const PAGES: [PageId, string][] = [["sessions", "Sessions"], ["session", "A session"], ["hub", "Hub"]]
const CTX: Record<PageId, string> = { sessions: "Sessions", session: "Speed up the search page", hub: "Hub, Machines" }
const lineOf = (q: Q) => q === "needs" ? ASK : NEWS
function AgentRow({ q, big, onClick }: any) {
  return (
    <button onClick={onClick} className={cx("flex w-full items-start gap-2.5 rounded-[10px] border border-[color:var(--ab)] p-2.5 text-left", big && "text-[16px]")}>
      <Mark size={big ? 38 : 32} q={q === "needs" ? "needs" : "quiet"} />
      <span className="min-w-0 flex-1"><span className="flex justify-between"><b className="font-semibold">Collie</b><span className="text-[0.85em] text-[color:var(--tr)]">Your agent</span></span><span className="line-clamp-2 text-[color:var(--tr)]">{lineOf(q)}</span></span>
    </button>
  )
}
function Rows({ sel, big }: any) {
  return <>{ROWS.map((r, i) => (
    <div key={r.t} className={cx("flex gap-3 rounded-[8px] px-2", big ? "py-3" : "py-2", sel === i && "bg-[color:var(--rs)]")}>
      <span className="pt-0.5">{glyph(r.s, big ? 17 : 13)}</span>
      <span className="min-w-0 flex-1"><span className="flex gap-2"><b className="min-w-0 flex-1 truncate font-semibold">{r.t}</b><span className="text-[0.87em] text-[color:var(--tr)]">{r.a}</span></span>
        <span className={cx("block truncate", r.s === "ask" ? "text-[color:var(--at)]" : "text-[color:var(--tr)]")}>{r.p}</span></span>
    </div>))}</>
}
function Rail({ page, top }: any) {
  const items: [any, string | null][] = [[Search, null], [MessageSquareText, "s"], [ListChecks, null], [Workflow, "hub"], [Blocks, null], [Bot, null]]
  return (
    <div className="flex h-full w-[76px] shrink-0 flex-col items-center gap-1 border-r border-[color:var(--st)] bg-[color:var(--pn)] pb-3">
      <div className="flex h-[44px] items-center gap-2 self-start pl-3">{["#ff5f57", "#febc2e", "#28c840"].map(c => <i key={c} className="size-3 rounded-full" style={{ background: c }} />)}</div>
      <span className="grid h-8 w-10 place-items-center text-[color:var(--sc)]"><PanelLeft className="size-4" /></span>
      {top}
      {items.map(([I, k], i) => <span key={i} className={cx("grid h-8 w-10 place-items-center rounded-[6px] text-[color:var(--sc)]", ((k === "s" && page !== "hub") || k === page) && "bg-[color:var(--rs)] !text-[color:var(--tx)]")}><I className="size-[17px]" /></span>)}
      <i className="my-2 h-px w-8 bg-[color:var(--st)]" />
      <span className="grid h-8 w-10 place-items-center text-[color:var(--sc)]"><MessageCircle className="size-[17px]" /></span>
      {[["S", "#2E7D7A"], ["A", "#a86a1f"], ["P", "#7a4d8f"]].map(([l, c]) => <span key={l} className="grid h-8 place-items-center"><span className="grid size-[22px] place-items-center rounded-[6px] text-[11px] font-bold text-white" style={{ background: c }}>{l}</span></span>)}
      <span className="mt-auto text-[color:var(--sc)]"><Settings className="size-[17px]" /></span>
    </div>
  )
}
function SessionPane({ inset, clear }: any) {
  return (
    <div className="flex h-full min-w-0 flex-1 flex-col">
      <div className="mx-auto flex w-full max-w-[720px] items-start px-6 py-3" style={{ paddingRight: 24 + (inset ?? 0) }}>
        <div className="min-w-0"><div className="truncate text-[15px] font-bold">Speed up the search page</div><div className="flex items-center gap-1.5 truncate text-[color:var(--sc)]">{glyph("run")}Running · storefront · studio</div></div>
        <span className="ml-auto flex gap-3 pt-1 text-[color:var(--sc)]"><SquareTerminal className="size-4" /><Search className="size-4" /><Info className="size-4" /><Ellipsis className="size-4" /></span>
      </div>
      <div className="mx-auto flex min-h-0 w-full max-w-[720px] flex-1 flex-col justify-end gap-4 overflow-hidden px-6 pb-4">
        <Me>Search takes three seconds on a big shop. Make it feel instant.</Me>
        <div>The slow part is one query that reads every product. I added an index and now load results as you type.</div>
        <div className="rounded-[10px] border border-[color:var(--st)] bg-[color:var(--cd)] px-3 py-2 text-[color:var(--sc)]"><div className="flex items-center gap-2 py-0.5"><Check className="size-3.5" />Edited search.ts</div><div className="flex items-center gap-2 py-0.5"><Check className="size-3.5" />Ran 42 tests, 2 left to fix</div></div>
        <div>Results now show in 0.2 seconds. Two old tests expect the slow page, so I am updating them.</div>
        <div className="flex items-center gap-2 text-[color:var(--sc)]">{glyph("run")}Working… 2:14</div>
      </div>
      <div className="mx-auto w-full max-w-[744px] px-6 pb-3" style={{ paddingRight: 24 + (clear ?? 0) }}><Composer hint="Queue a follow-up…" /><div className="flex gap-4 px-2 pt-2 text-[12px] text-[color:var(--tr)]"><span className="flex items-center gap-1"><Monitor className="size-3.5" />studio</span><span className="flex items-center gap-1"><CircleUser className="size-3.5" />main</span></div></div>
    </div>
  )
}
function HubPaneMock() {
  return (
    <div className="h-full flex-1 p-6 pt-3.5">
      <div className="text-[15px] font-bold">Hub</div><div className="mb-4 text-[color:var(--sc)]">All 3 machines connected</div>
      <div className="mb-4 flex gap-1.5">{["Overview", "Devices", "Machines", "Providers", "People"].map(t => <span key={t} className={cx("rounded-[6px] px-3 py-1", t === "Machines" ? "bg-[color:var(--rs)]" : "text-[color:var(--sc)]")}>{t}</span>)}</div>
      <div className="max-w-[720px] overflow-hidden rounded-[10px] border border-[color:var(--st)] bg-[color:var(--cd)]">
        {[["studio", "2 running", "24/7"], ["loft-mini", "1 running", "24/7"], ["workbench", "Idle", ""]].map(([n, s, a], i) => <div key={n} className={cx("flex h-[52px] items-center gap-3 px-3", i && "border-t border-[color:var(--st)]")}><Monitor className="size-4 text-[color:var(--sc)]" /><b className="w-40 font-medium">{n}</b><span className="flex items-center gap-1.5 text-[color:var(--sc)]"><i className="size-2 rounded-full bg-[color:var(--ok)]" />Connected</span><span className="ml-8 text-[color:var(--sc)]">{s}</span><span className="ml-auto text-[color:var(--tr)]">{a}</span><ChevronRight className="size-4 text-[color:var(--tr)]" /></div>)}
      </div>
    </div>
  )
}
function HerderWindow({ page, pinned, onPinned, q, railTop, corner, foot, dock, over, hideList, inset, clear }: any) {
  return (
    <div className="relative flex h-[740px] w-[1200px] flex-col overflow-hidden bg-[color:var(--cv)]">
      <div className="flex min-h-0 flex-1">
        <Rail page={page} top={railTop} />
        <div className="relative flex min-w-0 flex-1">
          {page === "hub" ? <HubPaneMock /> : <>
            {!hideList && <div className="w-[380px] shrink-0 border-r border-[color:var(--st)] bg-[color:var(--pn)] p-4 pt-3">
              <div className="mb-3 flex items-start"><div><div className="flex items-center gap-1 text-[15px] font-bold">Sessions<ChevronDown className="size-3.5" /></div><div className="text-[color:var(--sc)]">5 open · 2 working</div></div><span className="ml-auto flex items-center gap-2"><ArrowUpDown className="size-4 text-[color:var(--sc)]" /><Btn main><Plus className="size-3.5" />New session</Btn></span></div>
              {pinned && <div className="mb-2"><AgentRow q={q} onClick={onPinned} /></div>}
              <div className="py-2 font-semibold">Today <span className="font-normal text-[color:var(--tr)]">5</span></div>
              <Rows sel={page === "session" ? 0 : -1} />
            </div>}
            {page === "session" ? <SessionPane inset={inset} clear={clear} /> : <div className="grid flex-1 place-items-center text-center"><div><MessageSquareText className="mx-auto mb-2 size-6 text-[color:var(--tr)]" /><b className="font-semibold">No session open</b><div className="text-[color:var(--sc)]">Pick one from the list.</div></div></div>}
          </>}
          {corner && <div className="absolute right-4 top-2.5 z-10">{corner}</div>}
          {over}
        </div>
        {dock}
      </div>
      {foot}
    </div>
  )
}

/* ---------- the Mac's screen with another app in front, 1200 x 740 ---------- */
function Desktop({ bar, children }: any) {
  return (
    <div className="relative h-[740px] w-[1200px] overflow-hidden" style={{ background: "linear-gradient(135deg,var(--wa),var(--wb))" }}>
      <div className="flex h-[26px] items-center gap-4 bg-[color:var(--gl)] px-3 text-[13px]"><Command className="size-3.5" /><b>Notes</b>{["File", "Edit", "Format", "View", "Window", "Help"].map(m => <span key={m}>{m}</span>)}
        <span className="ml-auto flex items-center gap-3.5">{bar}<Wifi className="size-4" /><BatteryFull className="size-4" /><Search className="size-3.5" /><span>Tue 09:41</span></span></div>
      <div className="absolute left-[120px] top-[70px] flex h-[590px] w-[860px] overflow-hidden rounded-[12px] border border-[color:var(--ss)] bg-[color:var(--cd)]" style={{ boxShadow: "var(--fl)" }}>
        <div className="w-[210px] border-r border-[color:var(--st)] bg-[color:var(--pn)] p-3"><div className="mb-5 flex gap-2">{["#ff5f57", "#febc2e", "#28c840"].map(c => <i key={c} className="size-3 rounded-full" style={{ background: c }} />)}</div>{["Weekend trip", "Garden plan", "Books to read"].map((n, i) => <div key={n} className={cx("rounded-[6px] px-2 py-1.5", !i && "bg-[color:var(--rs)]")}><b className="font-medium">{n}</b><div className="text-[11px] text-[color:var(--tr)]">{["Today", "Yesterday", "Friday"][i]}</div></div>)}</div>
        <div className="flex-1 p-8 text-[15px] leading-[1.9]"><div className="mb-3 text-[22px] font-bold">Weekend trip</div><p className="text-[color:var(--sc)]">Train leaves at 08:12, so pack on Friday.</p>{["Rain jacket", "Two chargers", "Paper map", "Snacks for the ferry", "Swimming things"].map((t, i) => <div key={t} className="flex items-center gap-2.5">{i < 2 ? <CircleCheck className="size-4 text-[color:var(--ac)]" /> : <Circle className="size-4 text-[color:var(--id)]" />}{t}</div>)}<p className="mt-4 text-[color:var(--sc)]">Ask the house about late arrival.</p></div>
      </div>
      {children}
    </div>
  )
}

/* ---------- the voice hotkey: one key, held or tapped ---------- */
type V = "idle" | "listen" | "sent" | "answer" | "cancel" | "nomic"
const WORDS = SAID.split(" ")
const STEPS: [V, string][] = [["idle", "Before"], ["listen", "Listening"], ["sent", "Sent"], ["answer", "Answer"], ["cancel", "Escape"], ["nomic", "No microphone"]]
function useVoice(first: V = "listen") {
  const [st, setSt] = useState<V>(first)
  const [n, setN] = useState(WORDS.length)
  const [held, setHeld] = useState(false)
  const down = useRef(0), timer = useRef<any>(0), latched = useRef(false)
  const clear = () => { clearInterval(timer.current); clearTimeout(timer.current) }
  useEffect(() => clear, [])
  const send = () => { clear(); latched.current = false; setN(WORDS.length); setSt("sent"); timer.current = setTimeout(() => setSt("answer"), 2200) }
  return {
    st, held, said: WORDS.slice(0, n).join(" "),
    jump: (s: V) => { clear(); latched.current = false; setN(WORDS.length); setSt(s) },
    press: () => {
      setHeld(true)
      if (latched.current) { send(); down.current = 0; return }
      clear(); down.current = Date.now(); setN(0); setSt("listen")
      timer.current = setInterval(() => setN(x => Math.min(WORDS.length, x + 1)), 190)
    },
    release: () => {
      setHeld(false)
      if (!down.current) return
      if (Date.now() - down.current > 350) send(); else latched.current = true
      down.current = 0
    },
  }
}
type Voice = ReturnType<typeof useVoice>
const Hint = ({ children }: any) => <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px] text-[color:var(--sc)]">{children}</div>
const NoMic = () => <div><div className="flex items-center gap-2 font-semibold"><MicOff className="size-4 text-[color:var(--at)]" />herder can’t use the microphone</div><div className="mb-2.5 mt-0.5 text-[color:var(--sc)]">Allow it once in System Settings, or type to Collie.</div><div className="flex gap-2"><Btn main>Open System Settings</Btn><Btn>Type instead</Btn></div></div>
const Cancelled = () => <div className="flex items-center gap-2 text-[color:var(--sc)]"><X className="size-4" />Cancelled. Nothing was sent.</div>
/** What the voice shows in each state; each concept puts it in a place of its own. */
function VoiceBody({ v }: { v: Voice }) {
  if (v.st === "nomic") return <NoMic />
  if (v.st === "cancel") return <Cancelled />
  if (v.st === "listen") return <div className="space-y-2.5"><div className="flex items-center gap-2"><Wave n={26} /><span className="text-[color:var(--sc)]">Listening</span></div><div className="min-h-[56px] text-[15px]">{v.said || <span className="text-[color:var(--tr)]">Say it…</span>}<span className="ml-0.5 inline-block h-4 w-0.5 translate-y-0.5 bg-[color:var(--ac)]" /></div><Hint><span>Let go to send</span><span><Cap>Esc</Cap> cancels</span></Hint></div>
  return <div className="space-y-2.5"><div className="flex"><Me>{SAID}</Me></div>{v.st === "sent" ? <div className="flex items-center gap-2 text-[color:var(--sc)]"><Check className="size-4 text-[color:var(--ok)]" />Sent to Collie<button className="ml-auto flex items-center gap-1 text-[color:var(--ac)]"><Undo2 className="size-3.5" />Undo</button></div>
    : <><div>{ANSWER}</div><div className="flex gap-2"><Btn main><Mic className="size-3.5" />Reply</Btn><Btn>Open in herder</Btn></div></>}</div>
}

/* ---------- iPhone, 390 x 844 ---------- */
function Phone({ children, wall, island, tone }: any) {
  return (
    <div className={cx("relative h-[844px] w-[390px] overflow-hidden text-[16px]", wall ? "text-white" : "bg-[color:var(--cv)]")} style={wall ? { background: "linear-gradient(160deg,#22406b,#5b3d6e 60%,#1f2c47)" } : tone ? { background: tone } : undefined}>
      <div className="absolute inset-x-0 top-0 z-30 flex h-[54px] items-center justify-between px-9 text-[16px] font-semibold"><span>9:41</span><span className="flex gap-1.5"><Wifi className="size-[18px]" /><BatteryFull className="size-5" /></span></div>
      {island ?? <div className="absolute left-1/2 top-[11px] z-40 h-[35px] w-[122px] -translate-x-1/2 rounded-full bg-black" />}
      {children}
      <i className="absolute bottom-2 left-1/2 z-50 h-[5px] w-[136px] -translate-x-1/2 rounded-full bg-current opacity-80" />
    </div>
  )
}
const Glass = ({ children, className, style }: any) => <div style={style} className={cx("border border-[color:var(--ss)] bg-[color:var(--gl)]", className)}>{children}</div>
function Tabs({ page, extra, above }: any) {
  const t: [any, string][] = [[MessageSquareText, "Sessions"], [MessageCircle, "Chats"], [Folder, "Projects"], [Workflow, "Hub"]]
  return (
    <div className="absolute inset-x-4 bottom-6 z-10 space-y-2.5">{above}
      <div className="flex items-center gap-2.5"><Glass className="flex h-[62px] flex-1 items-center justify-around rounded-full px-2">{t.map(([I, l]) => <span key={l} className={cx("flex flex-col items-center text-[11px]", (page === "hub" ? l === "Hub" : l === "Sessions") ? "text-[color:var(--ac)]" : "text-[color:var(--sc)]")}><I className="size-[22px]" />{l}</span>)}</Glass>{extra}</div>
    </div>
  )
}
const NavCircle = ({ children }: any) => <span className="grid size-11 place-items-center rounded-full border border-[color:var(--ss)] bg-[color:var(--cd)]">{children}</span>
function PhonePage({ page, pinned, q, onPinned, nav, tabs, over }: any) {
  return (
    <Phone>
      {page === "session" ? <>
        <div className="absolute inset-x-4 top-[60px] flex items-center gap-2"><NavCircle><ChevronLeft className="size-6" /></NavCircle><span className="ml-auto" />{nav}<NavCircle><Ellipsis className="size-5" /></NavCircle></div>
        <div className="flex h-full flex-col px-4 pb-7 pt-[114px]"><div className="text-[21px] font-bold leading-tight">Speed up the search page</div><div className="mt-1 flex items-center gap-1.5 text-[14px] text-[color:var(--sc)]">{glyph("run")}Running · storefront</div>
          <div className="flex min-h-0 flex-1 flex-col justify-end gap-4 overflow-hidden py-4"><Me>Search takes three seconds on a big shop. Make it feel instant.</Me><div>The slow part is one query that reads every product. I added an index and now load results as you type.</div><div>Results now show in 0.2 seconds. Two old tests expect the slow page, so I am updating them.</div><div className="flex items-center gap-2 text-[color:var(--sc)]">{glyph("run")}Working… 2:14</div></div>
          <Composer big hint="Queue a follow-up…" /></div>
      </> : <>
        <div className="absolute inset-x-4 top-[60px] flex items-center justify-end gap-2">{nav}<NavCircle><Plus className="size-6" /></NavCircle></div>
        <div className="px-4 pt-[114px]"><div className="mb-3 text-[30px] font-bold">{page === "hub" ? "Hub" : "Sessions"}</div>
          {page === "hub" ? <div className="overflow-hidden rounded-[14px] border border-[color:var(--st)] bg-[color:var(--cd)]">{["studio", "loft-mini", "workbench"].map((m, i) => <div key={m} className={cx("flex h-[60px] items-center gap-3 px-4", i && "border-t border-[color:var(--st)]")}><Monitor className="size-5 text-[color:var(--sc)]" /><span>{m}<span className="block text-[13px] text-[color:var(--sc)]">Connected</span></span><ChevronRight className="ml-auto size-5 text-[color:var(--tr)]" /></div>)}</div>
            : <>{pinned && <div className="mb-3"><AgentRow big q={q} onClick={onPinned} /></div>}<div className="text-[17px] font-semibold">Today</div><div className="-mx-1"><Rows big /></div></>}</div>
        {tabs}
      </>}
      {over}
    </Phone>
  )
}
const Sheet = ({ children, h = 470, grab = true }: any) => <div className="absolute inset-x-0 bottom-0 z-40 overflow-hidden rounded-t-[30px] border-t border-[color:var(--ss)] bg-[color:var(--cv)] pb-5" style={{ height: h, boxShadow: "0 -10px 50px rgba(0,0,0,.45)" }}>{grab && <i className="absolute left-1/2 top-1.5 z-10 h-[5px] w-9 -translate-x-1/2 rounded-full bg-[color:var(--id)]" />}<div className="h-full pt-0.5">{children}</div></div>
const Scrim = ({ onClick }: any) => <button aria-label="Close" onClick={onClick} className="absolute inset-0 z-30 bg-black/35" />

/** The ways iOS lets a person in from outside the app. */
const WAYS = [["action", "Action button"], ["control", "Control Centre"], ["lock", "Lock Screen"], ["siri", "Siri"]] as const
function WayIn({ way }: { way: string }) {
  if (way === "control") return <Phone wall><div className="absolute inset-0 bg-black/45" /><div className="absolute inset-x-7 top-[120px] grid grid-cols-4 gap-4">
    <div className="col-span-2 row-span-2 grid grid-cols-2 gap-3 rounded-[32px] bg-white/15 p-4">{[Plane, Wifi, Bluetooth, Globe].map((I, i) => <span key={i} className={cx("grid place-items-center rounded-full", i % 3 ? "bg-[#0a84ff]" : "bg-white/20")}><I className="size-6" /></span>)}</div>
    <div className="col-span-2 row-span-2 flex h-[152px] flex-col justify-between rounded-[32px] bg-white/15 p-4"><Music className="size-6" /><span className="text-[15px]">Not playing</span></div>
    {[Flashlight, Timer, Camera, Moon].map((I, i) => <span key={i} className="grid h-[68px] place-items-center rounded-full bg-white/15"><I className="size-6" /></span>)}
    <div className="col-span-2 flex h-[68px] items-center gap-3 rounded-full bg-white px-3 text-black ring-4 ring-[#0a84ff]"><Mark size={44} /><span className="text-[15px] font-semibold leading-tight">Talk to Collie</span></div><span className="grid h-[68px] place-items-center rounded-full bg-white/15"><Volume2 className="size-6" /></span><span className="grid h-[68px] place-items-center rounded-full bg-white/15"><Sun className="size-6" /></span>
  </div></Phone>
  if (way === "siri") return <Phone wall><div className="absolute inset-0" style={{ boxShadow: "inset 0 0 70px 14px rgba(255,120,200,.55), inset 0 0 120px 20px rgba(90,170,255,.6)" }} /><div className="absolute inset-x-6 bottom-20 space-y-3"><div className="ml-12 rounded-[22px] bg-white/20 px-4 py-3">Ask herder</div><div className="mr-8 rounded-[22px] bg-black/50 px-4 py-3">What should Collie do?</div></div></Phone>
  const lock = way === "lock"
  return <Phone wall>
    <div className="absolute inset-x-0 top-[88px] text-center"><div className="text-[19px]">Tuesday 14 July</div><div className="text-[88px] font-semibold leading-none">9:41</div>
      {lock && <div className="mx-auto mt-4 flex w-[300px] items-center gap-3 rounded-[18px] bg-white/20 p-3 text-left ring-4 ring-[#0a84ff]"><Mark size={40} /><span className="text-[15px] leading-tight"><b>Collie asks</b><br />Publish the release notes?</span></div>}</div>
    {!lock && <><div className="absolute left-0 top-[218px] h-[54px] w-[7px] rounded-r-md bg-[#0a84ff]" /><div className="absolute left-5 top-[218px] flex h-[54px] items-center gap-2 rounded-full bg-black/55 px-4 text-[15px]"><Mic className="size-5" />Hold: talk to Collie</div></>}
    <div className="absolute inset-x-12 bottom-14 flex justify-between"><span className="grid size-[52px] place-items-center rounded-full bg-black/40"><Flashlight className="size-6" /></span><span className={cx("grid size-[52px] place-items-center rounded-full", lock ? "bg-[#0a84ff] ring-4 ring-white/50" : "bg-black/40")}>{lock ? <Mic className="size-6" /> : <Camera className="size-6" />}</span></div>
  </Phone>
}
const PhoneListen = ({ big }: any) => <div className="space-y-4"><div className="flex items-center gap-3"><Mark size={40} ring /><Wave n={30} h={30} /></div><div className={big ? "text-[25px] font-semibold leading-snug" : "text-[17px]"}>{SAID}</div><div className="flex items-center gap-3"><Btn big>Cancel</Btn><Btn big main><ArrowUp className="size-5" />Send</Btn></div></div>

/* ---------- the four concepts ---------- */
type W = { page: PageId; open: boolean; set: (o: boolean) => void; q: Q; chip?: string; drop?: () => void }
const Pop = ({ children, style, className }: any) => <div className={cx("absolute z-20 overflow-hidden rounded-[14px] border border-[color:var(--ss)] bg-[color:var(--cv)]", className)} style={{ boxShadow: "var(--fl)", ...style }}>{children}</div>
const CMark = ({ q, onClick, size = 30, className }: any) => <button aria-label="Collie" onClick={onClick} className={cx("rounded-full", className)}><Mark size={size} q={q} /></button>

function FootLine({ q, set, open }: any) {
  return (
    <div className="flex h-[36px] shrink-0 items-center gap-2.5 border-t border-[color:var(--st)] bg-[color:var(--pn)] px-3">
      <button onClick={() => set(!open)} className="flex min-w-0 flex-1 items-center gap-2.5 text-left"><Mark size={22} q={q === "needs" ? "needs" : "quiet"} /><b className="font-semibold">Collie</b>
        <span className={cx("truncate", q === "needs" ? "text-[color:var(--at)]" : q === "news" ? "text-[color:var(--tx)]" : "text-[color:var(--tr)]")}>{q === "quiet" ? "Following 5 sessions" : lineOf(q)}</span></button>
      {q === "needs" && <><Btn main>Publish</Btn><Btn>Wait</Btn></>}
      <span className="flex items-center gap-1.5 text-[12px] text-[color:var(--tr)]"><Mic className="size-4 text-[color:var(--sc)]" />Hold {KEY.slice(0, 3).join("")} Space</span>
    </div>
  )
}
const BubbleTeaser = ({ q }: any) => q === "quiet" ? null : <div className="flex max-w-[300px] items-center gap-2 rounded-[14px] border border-[color:var(--ss)] bg-[color:var(--cd)] px-3 py-2" style={{ boxShadow: "var(--fl)" }}><span className={q === "needs" ? "text-[color:var(--at)]" : ""}>{lineOf(q)}</span></div>
function CenterPanel({ children, style }: any) {
  return <div className="absolute left-1/2 z-30 w-[620px] -translate-x-1/2 overflow-hidden rounded-[20px] border border-[color:var(--ss)] bg-[color:var(--gl)]" style={{ boxShadow: "var(--fl)", ...style }}>{children}</div>
}
function CenterAsk({ q, chip }: any) {
  return <>
    <div className="flex items-center gap-3 px-5 py-4 text-[20px]"><Mark size={32} /><span className="flex-1 text-[color:var(--tr)]">Ask Collie, or hold the key and talk</span><Mic className="size-5 text-[color:var(--sc)]" /></div>
    <div className="space-y-3 border-t border-[color:var(--st)] px-5 py-4 text-[14px]">
      {q === "needs" ? <Question /> : <><div className="flex text-[13px]"><Me>The sign-in button does nothing on small screens. Can you get it fixed?</Me></div><div>It is fixed and merged. The button works on every screen size now.</div></>}
    </div>
    <div className="flex items-center gap-4 border-t border-[color:var(--st)] px-5 py-2.5 text-[12px] text-[color:var(--sc)]"><span><Cap>Return</Cap> send</span><span><Cap>Esc</Cap> close</span><span className="ml-auto"><Cap>⌘ Return</Cap> open the whole chat</span></div>
  </>
}

type Concept = {
  name: string; sum: string; where: string; call: string; replaces: string; size: string; cost: string; risk: string
  mac: (w: W) => any; macNote: Record<PageId, string>; focus: Box; voice: (v: Voice) => any; bar?: (v: Voice) => any; vfocus: Box; voiceNote: string
  phone: (w: W) => any; phoneNote: string; after: any; afterNote: string; signal: (q: Q) => any; signalNote: [string, string, string]
  good: string[]; bad: string[]; linux: string; web: string; space: string
}
const C: Record<string, Concept> = {
  D: {
    name: "Status line and capsule", sum: "One line at the foot of every screen says how things stand and opens the chat. While you talk, a small capsule hangs from the menu bar.",
    where: "One line at the bottom, everywhere", call: "The line, the menu bar mark, or ⌘J", replaces: "The pinned row: the line says the same words",
    size: "Medium", cost: "36 points at the foot of the window, one menu bar item, and one line above the tabs on the iPhone.", space: "36 pt line, always",
    risk: "On the iPhone, recording without opening herder needs a Live Activity, which herder does not have yet. It can come second: until then the button opens the app.",
    mac: w => <HerderWindow page={w.page} q={w.q} foot={<FootLine q={w.q} set={w.set} open={w.open} />}
      over={w.open && <Pop style={{ left: 12, bottom: 12, width: 356, height: 580 }}><Chat q={w.q} onClose={() => w.set(false)} /></Pop>} />,
    macNote: { sessions: "The chat rises from the line, over the list.", session: "The chat opens over the list, so the session stays readable. The line sits right under the message box, so it shows only words and a microphone, never a text field.", hub: "The same line on every page." },
    focus: { x: 0, y: 105, w: 456, h: 635 },
    bar: v => <Mark size={18} />,
    voice: v => v.st !== "idle" && <div className="absolute left-1/2 top-[34px] z-30 -translate-x-1/2 border border-[color:var(--ss)] bg-[color:var(--gl)]" style={{ boxShadow: "var(--fl)", borderRadius: 24, width: v.st === "listen" ? 470 : 400 }}>
      {v.st === "listen" ? <div className="flex items-start gap-3 px-3.5 py-2.5"><Mark size={26} /><div className="min-h-[38px] min-w-0 flex-1 self-center leading-[19px]">{v.said || <span className="text-[color:var(--tr)]">Say it…</span>}<div className="mt-1 text-[11px] text-[color:var(--tr)]">Let go to send · Esc cancels</div></div><Wave n={10} h={26} /></div>
        : v.st === "sent" ? <div className="flex items-center gap-2.5 px-4 py-2.5"><Check className="size-4 text-[color:var(--ok)]" />Sent to Collie<button className="ml-auto flex items-center gap-1 text-[color:var(--ac)]"><Undo2 className="size-3.5" />Undo</button></div>
        : <div className="px-4 py-3.5">{v.st === "answer" ? <div className="flex gap-3"><Mark size={26} /><div><div className="mb-2.5">{ANSWER}</div><div className="flex gap-2"><Btn main><Mic className="size-3.5" />Reply</Btn><Btn>Open chat</Btn></div></div></div> : <VoiceBody v={v} />}</div>}
    </div>,
    vfocus: { x: 355, y: 0, w: 490, h: 250 },
    voiceNote: "A capsule hangs under the menu bar while you talk, at the edge of your work, and shrinks to “Sent”. The answer drops down in the same spot for eight seconds, then waits in the line and behind the menu bar mark. If you quit the menu bar item, the key still works.",
    phone: w => { const line = <button onClick={() => w.set(true)} className="flex h-[50px] w-full items-center gap-2.5 rounded-full border border-[color:var(--ss)] bg-[color:var(--gl)] px-2.5 text-left text-[15px]"><Mark size={32} q={w.q === "needs" ? "needs" : "quiet"} /><span className={cx("min-w-0 flex-1 truncate", w.q === "needs" ? "text-[color:var(--at)]" : w.q === "quiet" ? "text-[color:var(--sc)]" : "")}>{w.q === "quiet" ? "Following 5 sessions" : w.q === "needs" ? "Publish the release notes?" : NEWS}</span><Mic className="mr-2 size-5 text-[color:var(--sc)]" /></button>
      return <PhonePage page={w.page} q={w.q} nav={w.page === "session" && <CMark size={44} q={w.q} onClick={() => w.set(true)} />} tabs={<Tabs page={w.page} above={line} />}
        over={w.open && <><Scrim onClick={() => w.set(false)} /><Sheet h={740}><Chat big q={w.q} onClose={() => w.set(false)} pad="p-4" /></Sheet></>} /> },
    phoneNote: "The line sits above the tabs, where Music shows what is playing; iOS has a built-in place for it. A session has no tabs, so there Collie’s mark moves to the top.",
    after: <Phone wall island={<div className="absolute left-1/2 top-[11px] z-40 w-[364px] -translate-x-1/2 rounded-[40px] bg-black p-5 text-[17px] text-white"><div className="mb-3 flex items-center gap-3"><Mark size={36} /><b>Collie is listening</b><span className="ml-auto"><Wave n={12} h={26} /></span></div><div className="mb-4 leading-snug">{SAID}</div><div className="flex gap-2.5 text-[15px] font-semibold"><span className="flex-1 rounded-full bg-white/20 py-2.5 text-center">Cancel</span><span className="flex-1 rounded-full bg-[#0a84ff] py-2.5 text-center">Send</span></div></div>}><div className="grid grid-cols-4 gap-x-6 gap-y-7 px-7 pt-[290px]">{["#e8685a", "#5aa9e8", "#58b87a", "#e8b45a", "#8d73d9", "#53b8b3", "#d96fa0", "#7f8b99", "#c98a5b", "#5c7be0", "#6bb35f", "#b86be0"].map(c => <span key={c} className="aspect-square rounded-[16px]" style={{ background: c }} />)}</div></Phone>,
    afterNote: "You stay where you are: the words show in the Dynamic Island. This is the second step; until then herder opens and listens.",
    signal: q => <div className="flex h-[58px] items-center"><div className="flex w-full items-center gap-2 border-y border-[color:var(--st)] bg-[color:var(--pn)] px-3 py-2"><Mark size={22} q={q === "needs" ? "needs" : "quiet"} /><span className={cx("min-w-0 flex-1", q === "needs" ? "text-[color:var(--at)]" : q === "quiet" ? "text-[color:var(--tr)]" : "")}>{q === "quiet" ? "Following 5 sessions" : q === "needs" ? "Publish the release notes?" : NEWS}</span></div></div>,
    signalNote: ["“Following 5 sessions”, in grey.", "The latest news in plain text. No dot, no count, nothing pops up.", "The question in amber, with its answers in the line. The menu bar mark turns amber too."],
    good: ["Says how things stand without a click, on every screen.", "The same idea on the Mac and the iPhone, where iOS has a place for it.", "The voice capsule stays at the top edge of the screen.", "On the Mac the chat opens over the list, not the session."],
    bad: ["Always takes a line, also when there is nothing to say.", "In a session it sits right under the message box: two places to talk. With the list hidden, the chat covers part of the session.", "A Mac with a full menu bar can hide the mark behind the notch."],
    linux: "The line carries over as it is. The capsule works on KDE and Hyprland; on GNOME it is a small normal window, or a notification. GNOME shows no menu bar mark without an extension.",
    web: "The line works on every page. No capsule outside the browser tab.",
  },
}

/* ---------- page parts ---------- */
const Seg = ({ items, value, onChange, label }: any) => (
  <div role="group" aria-label={label} className="inline-flex max-w-full flex-wrap gap-1 rounded-lg bg-muted p-1">
    {items.map(([k, l]: any) => <button key={k} aria-pressed={value === k} onClick={() => onChange(k)} className={cx("min-h-9 rounded-md px-3 text-sm font-medium", value === k ? "bg-background text-foreground shadow-sm dark:bg-white/15" : "text-muted-foreground")}>{l}</button>)}
  </div>
)
const Sect = ({ n, title, children, sub }: any) => <section className="space-y-4 border-t pt-8"><div><h2 className="text-lg font-semibold tracking-tight">{n && <span className="mr-2 text-muted-foreground">{n}</span>}{title}</h2>{sub && <p className="mt-1 max-w-2xl text-sm text-muted-foreground">{sub}</p>}</div>{children}</section>
const Note = ({ children }: any) => <p className="max-w-2xl text-sm text-muted-foreground">{children}</p>
const states: [Q, string][] = [["quiet", "Quiet"], ["news", "Has news"], ["needs", "Needs you"]]
function Shell({ children }: any) {
  const [dark, set] = useState(() => typeof matchMedia === "undefined" || matchMedia("(prefers-color-scheme: dark)").matches)
  return <Look.Provider value={{ dark, set }}><div className="min-h-screen bg-background text-foreground"><main className="mx-auto max-w-5xl space-y-10 px-4 py-8 sm:px-6">{children}</main></div></Look.Provider>
}
function LookSwitch() { const { dark, set } = useContext(Look); return <Seg label="Look of the mockups" items={[["d", "Dark app"], ["l", "Light app"]]} value={dark ? "d" : "l"} onChange={(v: string) => set(v === "d")} /> }
const PageKeys = () => <span className="inline-flex flex-wrap gap-1 align-middle">{KEY.map(k => <kbd key={k} className="rounded-md border bg-card px-2 py-0.5 font-sans text-sm font-medium">{k}</kbd>)}</span>

function VoiceDemo({ c }: { c: Concept }) {
  const v = useVoice()
  return (
    <div className="space-y-4">
      <Stage w={1200} h={740} focus={c.vfocus}><Desktop bar={c.bar?.(v)}>{c.voice(v)}</Desktop></Stage>
      <div className="flex flex-col gap-4 sm:flex-row sm:items-center">
        <button onPointerDown={e => { e.currentTarget.setPointerCapture(e.pointerId); v.press() }} onPointerUp={v.release} onPointerCancel={v.release} onContextMenu={e => e.preventDefault()}
          onKeyDown={e => { if (e.key === " " && !e.repeat) { e.preventDefault(); v.press() } }} onKeyUp={e => { if (e.key === " ") { e.preventDefault(); v.release() } }}
          className={cx("flex min-h-14 shrink-0 touch-none select-none items-center justify-center gap-3 rounded-xl border px-5 font-medium", v.held ? "bg-primary text-primary-foreground" : "bg-card shadow-sm")}>
          <Keyboard className="size-5" />Try the key: hold it, or tap it</button>
        <Seg label="Voice state" items={STEPS} value={v.st} onChange={v.jump} />
      </div>
      <Note>{c.voiceNote}</Note>
    </div>
  )
}
const VOICE_RULES: [any, string, string][] = [
  [Mic, "Hold", "Talk while the key is down. Let go and it is sent."],
  [MousePointerClick, "Tap", "Tap once to start, tap again to send. For longer messages. Same key, nothing to set."],
  [Undo2, "Undo", "For two seconds after you let go you can take it back. Only then does Collie get it."],
  [X, "Escape", "Stops at once. Nothing is sent, and the app you were in keeps the keyboard."],
  [MicOff, "No microphone", "The first press brings up the Mac’s own question. If the answer was no, herder says so and offers System Settings or typing."],
]
const Rules = () => <div className="grid gap-x-6 gap-y-4 sm:grid-cols-2 lg:grid-cols-3">{VOICE_RULES.map(([I, t, d]) => <div key={t} className="flex gap-3"><I className="mt-0.5 size-4 shrink-0 text-muted-foreground" /><div className="text-sm"><b className="font-semibold">{t}</b><p className="text-muted-foreground">{d}</p></div></div>)}</div>

function ConceptPage({ id }: { id: string }) {
  const c = C[id]
  const [page, setPage] = useState<PageId>("session")
  const [open, setOpen] = useState(true), [q, setQ] = useState<Q>("quiet")
  const [pp, setPp] = useState<PageId>("sessions"), [po, setPo] = useState(false), [pq, setPq] = useState<Q>("news")
  const [way, setWay] = useState("action"), [chip, setChip] = useState(true)
  const ctx = (p: PageId) => chip && p !== "sessions" ? CTX[p] : undefined
  return (
    <>
      <header className="space-y-5">
        <div className="flex items-start gap-4"><div><h1 className="text-2xl font-semibold tracking-tight">{c.name}</h1><p className="mt-1 max-w-2xl text-muted-foreground">{c.sum}</p></div></div>
        <dl className="grid gap-x-8 gap-y-3 text-sm sm:grid-cols-2 lg:grid-cols-4">{[["Where it lives", c.where], ["How you call it", c.call], ["Replaces", c.replaces], ["Build size", c.size]].map(([k, v]) => <div key={k}><dt className="text-muted-foreground">{k}</dt><dd className="font-medium">{v}</dd></div>)}</dl>
        <div className="flex flex-wrap items-center gap-3"><LookSwitch /><span className="text-sm text-muted-foreground">Mockup with made-up data. Nothing is built.</span></div>
      </header>

      <Sect n="1" title="In herder on the Mac" sub="Pick a screen, then open and close the chat here or in the picture.">
        <div className="flex flex-wrap gap-2"><Seg label="Screen" items={PAGES} value={page} onChange={setPage} /><Seg label="Chat" items={[["c", "Closed"], ["o", "Open"]]} value={open ? "o" : "c"} onChange={(v: string) => setOpen(v === "o")} /><Seg label="Collie" items={states} value={q} onChange={setQ} /></div>
        <Stage w={1200} h={740} focus={c.focus}>{c.mac({ page, open, set: setOpen, q, chip: ctx(page), drop: () => setChip(false) })}</Stage>
        <Note>{c.macNote[page]}</Note>
      </Sect>

      <Sect n="2" title="Talking to Collie from any Mac app" sub={<>herder is in the background here and Notes is in front. Suggested key: <PageKeys /></>}>
        <VoiceDemo c={c} /><Rules />
      </Sect>

      <Sect n="3" title="On the iPhone" sub="iOS has no hotkey that works in every app. The ways in below are the ones Apple offers, and you set each up once.">
        <div className="grid gap-8 md:grid-cols-3">
          <div className="min-w-0 space-y-3"><h3 className="text-sm font-semibold">Inside herder</h3><div className="flex flex-wrap gap-2"><Seg label="Screen on iPhone" items={[["sessions", "Sessions"], ["session", "A session"], ["hub", "Hub"]]} value={pp} onChange={setPp} /><Seg label="Chat on iPhone" items={[["c", "Closed"], ["o", "Open"]]} value={po ? "o" : "c"} onChange={(v: string) => setPo(v === "o")} /></div>
            <PhoneStage>{c.phone({ page: pp, open: po, set: setPo, q: pq, chip: ctx(pp), drop: () => setChip(false) })}</PhoneStage><Seg label="Collie on iPhone" items={states} value={pq} onChange={setPq} /><Note>{c.phoneNote}</Note></div>
          <div className="min-w-0 space-y-3"><h3 className="text-sm font-semibold">Ways in from outside herder</h3><Seg label="Way in" items={WAYS} value={way} onChange={setWay} />
            <PhoneStage><WayIn way={way} /></PhoneStage><Note>{({ action: "Hold the Action button. Only on iPhones that have one: the 15 Pro models and most since.", control: "A control you add to Control Centre yourself. The same control can go on the Lock Screen or the Action button.", lock: "A widget that shows a waiting question, and a control in place of the camera. The microphone starts on the Lock Screen; nothing is sent before Face ID.", siri: "“Ask herder”. Siri needs the app’s name in the phrase, so “Hey Collie” is not possible." } as any)[way]}</Note></div>
          <div className="min-w-0 space-y-3"><h3 className="text-sm font-semibold">Then, listening</h3><PhoneStage>{c.after}</PhoneStage><Note>{c.afterNote}</Note></div>
        </div>
      </Sect>

      <Sect n="4" title="When Collie has news or needs you" sub="No sound and no count in any concept. Work that goes to plan stays silent.">
        <div className="grid gap-5 md:grid-cols-3">{states.map(([k, l], i) => <div key={k} className="min-w-0 space-y-2"><h3 className="text-sm font-semibold">{l}</h3><Signal>{c.signal(k)}</Signal><Note>{c.signalNote[i]}</Note></div>)}</div>
      </Sect>

      <Sect n="5" title="What it costs">
        <div className="grid gap-6 md:grid-cols-2">
          <div><h3 className="mb-2 text-sm font-semibold">Strengths</h3><ul className="space-y-2 text-sm">{c.good.map(t => <li key={t} className="flex gap-2"><CirclePlus className="mt-0.5 size-4 shrink-0 text-emerald-700 dark:text-emerald-400" />{t}</li>)}</ul></div>
          <div><h3 className="mb-2 text-sm font-semibold">Weaknesses</h3><ul className="space-y-2 text-sm">{c.bad.map(t => <li key={t} className="flex gap-2"><CircleMinus className="mt-0.5 size-4 shrink-0 text-amber-700 dark:text-amber-400" />{t}</li>)}</ul></div>
        </div>
        <dl className="rounded-xl border bg-card text-sm">{[["Screen space", c.cost], ["Replaces", c.replaces], ["Build size", `${c.size}, a rough guess for the Mac and iPhone`], ["Main risk", c.risk]].map(([k, v]) => <div key={k} className="grid gap-1 border-b p-4 last:border-b-0 sm:grid-cols-[10rem_1fr]"><dt className="text-muted-foreground">{k}</dt><dd>{v}</dd></div>)}</dl>
      </Sect>

      <Sect n="6" title="Linux and the web app"><dl className="grid gap-6 text-sm sm:grid-cols-2"><div><dt className="font-semibold">Linux</dt><dd className="mt-1 text-muted-foreground">{c.linux}</dd></div><div><dt className="font-semibold">Web</dt><dd className="mt-1 text-muted-foreground">{c.web}</dd></div></dl><Note>Neither has voice input today, so on both the chat comes first and voice is separate work.</Note></Sect>
    </>
  )
}
const Signal = ({ children }: any) => { const { dark } = useContext(Look); return <div style={vars(dark)} className="min-h-[86px] content-center overflow-hidden rounded-xl bg-[color:var(--cv)] text-[13px] leading-[1.4] text-[color:var(--tx)] ring-1 ring-black/15 dark:ring-white/15">{children}</div> }
export default function Page() { return <Shell><ConceptPage id="D" /></Shell> }
