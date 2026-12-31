// Mockup of threaded replies in the personal agent's chat. Made-up data; not built into any
// app. Open it with `herder artifact preview docs/mockups/agent-threads.tsx`.
import React, { useLayoutEffect, useRef, useState } from "react"
import { ArrowUp, ChevronLeft, ChevronRight, Maximize2, Plus, X, Wifi, BatteryFull, Signal } from "lucide-react"

/* ---------- herder's own tokens (Theme.swift), as in agent-line.tsx ---------- */
const DARK = { cv: "#161616", pn: "#1c1c1c", cd: "#1f1f1f", sh: "#2a2a2a", st: "#363636", tx: "#ececec", sc: "#a3a3a3", tr: "#8a8a8a", ac: "#0a84ff", at: "#ff9f0a", bb: "#333336", fl: "0 12px 40px rgba(0,0,0,.55)" }
const LIGHT = { cv: "#f2f2f7", pn: "#e8e8ed", cd: "#ffffff", sh: "#f2f2f7", st: "#dcdce2", tx: "#1d1d1f", sc: "#5f5f64", tr: "#77777c", ac: "#007aff", at: "#b35c00", bb: "#e9e9eb", fl: "0 12px 40px rgba(0,0,0,.18)" }
const vars = (d: boolean) => Object.fromEntries(Object.entries(d ? DARK : LIGHT).map(([k, v]) => ["--" + k, v])) as any
const cx = (...a: any[]) => a.filter(Boolean).join(" ")
const APPLE = "-apple-system,BlinkMacSystemFont,'SF Pro Text',Inter,system-ui,sans-serif"
const WEB = "Inter,ui-sans-serif,system-ui,-apple-system,'Segoe UI',sans-serif"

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
function Frame({ w, h, dark, font = APPLE, round = 12, label, children }: any) {
  const [ref, width] = useWidth()
  const s = Math.min(1, width / w)
  return (
    <figure ref={ref} className="min-w-0">
      {width > 0 && (
        <div style={{ width: w * s, height: h * s, borderRadius: round, ...vars(dark) }} className="relative mx-auto overflow-hidden ring-1 ring-black/10">
          <div style={{ width: w, height: h, transform: `scale(${s})`, transformOrigin: "0 0", fontFamily: font }}
            className="absolute left-0 top-0 bg-[color:var(--cd)] text-[13px] leading-[1.42] text-[color:var(--tx)]">{children}</div>
        </div>
      )}
      <figcaption className="mt-2 text-center text-xs text-muted-foreground">{label}</figcaption>
    </figure>
  )
}

/* ---------- the made-up conversation ---------- */
type Status = "Working" | "Answered" | "Waiting" | "Done" | "Needs you"
type Row = { title: string; status: Status; last: string; replies: number; at: string; unread?: boolean }
const ROOT_AT = "9:12"
const ROOT = ["Morning! Three things:", "1. Some invite emails land in spam, can you look?", "2. Bump the Stripe SDK to v15 in billing‑api.", "3. What did we decide on the trial length for the pricing page?"]
const INVITES: Row = { title: "Invite emails land in spam", status: "Working", last: "A helper is checking the mail headers.", replies: 1, at: "9:13" }
const INVITES_LATER: Row = { ...INVITES, last: "The SPF record misses the mail provider; a helper is fixing it.", replies: 2, at: "10:20" }
const INVITES_ASKS: Row = { ...INVITES, status: "Needs you", last: "Send invites from acme.com or mail.acme.com?", replies: 3, at: "11:40", unread: true }
const STRIPE: Row = { title: "Stripe SDK v15 in billing‑api", status: "Working", last: "PR #418 is open; checks are running.", replies: 2, at: "9:31" }
const STRIPE_LATER: Row = { ...STRIPE, status: "Waiting", last: "Merged #418, on staging; production at 18:00.", replies: 5, at: "11:05", unread: true }
const STRIPE_SEEN: Row = { ...STRIPE_LATER, unread: false }
const TRIAL: Row = { title: "Trial length on the pricing page", status: "Answered", last: "14 days, as decided on 3 December.", replies: 1, at: "9:13" }
const MERGED = "Merged #418 and deployed to staging. Production goes out with the 18:00 release, as you asked."
const ASKS = "The fix needs one choice from you: should invites come from acme.com or mail.acme.com? mail.acme.com keeps them apart from marketing mail."

/* ---------- pieces of the chat ---------- */
function Mark({ size = 26 }: any) {
  return <div style={{ width: size, height: size, fontSize: size * 0.5 }} className="flex shrink-0 items-center justify-center rounded-full bg-[color:var(--ac)] font-semibold text-white">J</div>
}
function Time({ children }: any) {
  return <div className="py-1 text-center text-[11px] text-[color:var(--tr)]">{children}</div>
}
function Mine({ lines, dim }: { lines: string[]; dim?: number[] }) {
  return (
    <div className="flex justify-end">
      <div className="max-w-[82%] rounded-[18px] bg-[color:var(--bb)] px-3.5 py-2">
        {lines.map((l, i) => <div key={i} className={cx(dim && !dim.includes(i) && "text-[color:var(--tr)]")}>{l}</div>)}
      </div>
    </div>
  )
}
function Says({ children, meta }: any) {
  return (
    <div>
      <div>{children}</div>
      {meta && <div className="mt-0.5 text-[11px] text-[color:var(--tr)]">{meta}</div>}
    </div>
  )
}
function StatusWord({ s }: { s: Status }) {
  if (s === "Needs you") return <span className="text-[color:var(--at)]">Needs you</span>
  return <span>{s}</span>
}
/** One thread, collapsed into one line in the main stream. */
function ThreadLine({ row, open }: { row: Row; open?: boolean }) {
  return (
    <div className={cx("flex items-start gap-2 py-[7px]", open && "rounded-md bg-[color:var(--sh)] -mx-2 px-2")}>
      <div className="min-w-0 flex-1">
        <div className="flex items-baseline gap-2">
          <span className={cx("truncate", row.unread ? "font-semibold" : "font-medium")}>{row.title}</span>
          <span className="ml-auto shrink-0 text-[11px] text-[color:var(--tr)]">{row.replies} {row.replies === 1 ? "reply" : "replies"}</span>
        </div>
        <div className={cx("text-[12px] text-[color:var(--sc)]", row.status === "Needs you" ? "line-clamp-2" : "truncate")}><StatusWord s={row.status} /> · {row.last}</div>
      </div>
      <ChevronRight className="mt-[3px] size-3.5 shrink-0 text-[color:var(--tr)]" />
    </div>
  )
}
/** The threads one message of the person's made, under it. */
function Threads({ rows, open }: { rows: Row[]; open?: string }) {
  return (
    <div className="mb-1 ml-1 border-l-2 border-[color:var(--st)] pl-3">
      {rows.map((r, i) => (
        <div key={r.title} className={cx(i > 0 && "border-t border-[color:var(--st)]")}><ThreadLine row={r} open={open === r.title} /></div>
      ))}
    </div>
  )
}
/** A late update in a thread, shown again where the reader is: at the foot of the stream. */
function Update({ row, text }: { row: Row; text: string }) {
  return (
    <div className="mb-1">
      <div className="ml-1 border-l-2 border-[color:var(--st)] pl-3">
        <div className="flex items-baseline gap-2">
          <span className={cx("truncate", row.unread ? "font-semibold" : "font-medium")}>{row.title}</span>
          <span className="shrink-0 text-[12px] text-[color:var(--sc)]"><StatusWord s={row.status} /></span>
          <ChevronRight className="ml-auto size-3.5 shrink-0 self-center text-[color:var(--tr)]" />
        </div>
        <div className="mt-0.5">{text}</div>
      </div>
    </div>
  )
}
function Composer({ text, tight }: any) {
  return (
    <div className={cx("rounded-[16px] border border-[color:var(--st)] bg-[color:var(--cd)]", tight ? "px-3 py-2" : "px-3.5 py-2.5")}>
      <div className="text-[color:var(--tr)]">{text}</div>
      <div className="mt-2 flex items-center">
        <Plus className="size-4 text-[color:var(--sc)]" />
        <div className="ml-auto flex size-6 items-center justify-center rounded-full bg-[color:var(--st)]"><ArrowUp className="size-3.5 text-[color:var(--sc)]" /></div>
      </div>
    </div>
  )
}

/* ---------- what each state shows ---------- */
type State = "answered" | "thread" | "merged" | "asks" | "flat"
function MainStream({ state }: { state: State }) {
  const later = state === "merged" || state === "asks"
  const asks = state === "asks"
  return (
    <div className="flex flex-col gap-3">
      <Time>Yesterday 22:40</Time>
      <Says>Tonight's release went out. Nothing is waiting for you.</Says>
      <Time>Today {ROOT_AT}</Time>
      <Mine lines={ROOT} />
      <Threads rows={asks ? [INVITES_ASKS, STRIPE_SEEN, TRIAL] : later ? [INVITES_LATER, STRIPE_LATER, TRIAL] : [INVITES, STRIPE, TRIAL]} open={state === "thread" ? STRIPE.title : undefined} />
      {later && <>
        <Time>11:05</Time>
        <Update row={asks ? STRIPE_SEEN : STRIPE_LATER} text={MERGED} />
      </>}
      {asks && <>
        <Time>11:40</Time>
        <Update row={INVITES_ASKS} text={ASKS} />
      </>}
    </div>
  )
}
function ThreadBody({ merged }: { merged?: boolean }) {
  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-baseline text-[11px] text-[color:var(--tr)]"><span>From your message at {ROOT_AT} · request 2 of 3</span><span className="ml-auto text-[color:var(--ac)]">Show full message</span></div>
      <Mine lines={["Bump the Stripe SDK to v15 in billing‑api."]} />
      <Says meta="9:13">On it. A helper is upgrading Stripe to v15 in billing‑api. The webhook signature check changed in v15, so it updates that too.</Says>
      <Says meta="9:31">PR #418 is open; checks are running.</Says>
      <Mine lines={["Once it's on staging, ship it to production with tonight's release."]} />
      <Says meta="9:34">Will do. I'll hold it for the 18:00 release.</Says>
      {merged && <Says meta="11:05">{MERGED}</Says>}
    </div>
  )
}
/** What an app from before threads shows: one flat stream, as today. */
function FlatStream() {
  return (
    <div className="flex flex-col gap-3">
      <Time>Today {ROOT_AT}</Time>
      <Mine lines={ROOT} />
      <Says>On it. A helper is checking why invite emails land in spam.</Says>
      <Says>On it. A helper is upgrading Stripe to v15 in billing-api.</Says>
      <Says>14 days, as decided on 3 December in the pricing spec.</Says>
      <Mine lines={["Once it's on staging, ship it to production with tonight's release."]} />
      <Says>Will do. I'll hold it for the 18:00 release.</Says>
      <Time>11:05</Time>
      <Says>{MERGED}</Says>
    </div>
  )
}

/* ---------- Mac: the chat at the window's bottom right, 356 × 580 ---------- */
function MacHeader({ thread }: any) {
  if (thread) return (
    <div className="flex items-center gap-1.5 border-b border-[color:var(--st)] px-2.5 py-2">
      <ChevronLeft className="size-[18px] text-[color:var(--ac)]" />
      <div className="min-w-0 flex-1">
        <div className="truncate font-semibold">{STRIPE.title}</div>
        <div className="text-[11px] text-[color:var(--sc)]">Working · 4 replies</div>
      </div>
      <Maximize2 className="size-3.5 text-[color:var(--sc)]" /><X className="ml-2.5 size-4 text-[color:var(--sc)]" />
    </div>
  )
  return (
    <div className="flex items-center gap-2.5 border-b border-[color:var(--st)] px-3 py-2">
      <Mark />
      <div className="min-w-0 flex-1">
        <div className="font-semibold">Juniper</div>
        <div className="text-[11px] text-[color:var(--sc)]">Your agent · All machines</div>
      </div>
      <Maximize2 className="size-3.5 text-[color:var(--sc)]" /><X className="ml-2.5 size-4 text-[color:var(--sc)]" />
    </div>
  )
}
function Mac({ state, dark, label }: { state: State; dark: boolean; label: string }) {
  const thread = state === "thread"
  return (
    <Frame w={356} h={580} dark={dark} label={label}>
      <div className="flex h-full flex-col">
        <MacHeader thread={thread} />
        <div className="flex min-h-0 flex-1 flex-col justify-end overflow-hidden px-3.5 pb-2">
          {thread ? <ThreadBody /> : state === "flat" ? <FlatStream /> : <MainStream state={state} />}
        </div>
        <div className="px-3 pb-3"><Composer text={thread ? "Reply in this thread" : "Message Juniper"} tight /></div>
      </div>
    </Frame>
  )
}

/* ---------- iPhone: the chat as a sheet, 390 × 844 ---------- */
function Phone({ state, dark, label }: { state: State; dark: boolean; label: string }) {
  const thread = state === "thread"
  return (
    <Frame w={390} h={844} dark={dark} round={44} label={label}>
      <div className="flex h-full flex-col bg-[color:var(--pn)]">
        <div className="flex items-center justify-between px-8 pb-1 pt-[15px] text-[15px] font-semibold">
          <span>9:41</span>
          <span className="flex items-center gap-1.5"><Signal className="size-4" /><Wifi className="size-4" /><BatteryFull className="size-5" /></span>
        </div>
        <div className="mt-2 flex min-h-0 flex-1 flex-col rounded-t-[12px] bg-[color:var(--cd)] text-[15px] leading-[1.38]">
          <div className="mx-auto mt-1.5 h-[5px] w-9 rounded-full bg-[color:var(--st)]" />
          {thread ? (
            <div className="relative flex items-center border-b border-[color:var(--st)] px-2 pb-2.5 pt-2">
              <div className="flex items-center"><ChevronLeft className="size-6 text-[color:var(--ac)]" /><span className="text-[color:var(--ac)]">Juniper</span></div>
              <div className="absolute inset-x-[104px] min-w-0 text-center">
                <div className="truncate font-semibold">{STRIPE.title}</div>
                <div className="text-[12px] text-[color:var(--sc)]">Working · 4 replies</div>
              </div>
            </div>
          ) : (
            <div className="flex items-center gap-2.5 border-b border-[color:var(--st)] px-4 pb-2.5 pt-2">
              <Mark size={30} />
              <div className="min-w-0 flex-1">
                <div className="font-semibold">Juniper</div>
                <div className="text-[12px] text-[color:var(--sc)]">Your agent · All machines</div>
              </div>
              <div className="flex size-[30px] items-center justify-center rounded-full bg-[color:var(--sh)]"><X className="size-4 text-[color:var(--sc)]" /></div>
            </div>
          )}
          <div className="flex min-h-0 flex-1 flex-col justify-end overflow-hidden px-4 pb-2 [&_.text-\[11px\]]:text-[12px] [&_.text-\[12px\]]:text-[13px]">
            {thread ? <ThreadBody /> : <MainStream state={state} />}
          </div>
          <div className="px-3 pb-2"><Composer text={thread ? "Reply in this thread" : "Message Juniper"} /></div>
          <div className="mx-auto mb-2 mt-1 h-[5px] w-[134px] rounded-full bg-[color:var(--tx)]" />
        </div>
      </div>
    </Frame>
  )
}

/* ---------- web: the chat at the window's bottom right, 400 × 620 ---------- */
function Web({ state, dark, label }: { state: State; dark: boolean; label: string }) {
  const thread = state === "thread"
  return (
    <Frame w={400} h={620} dark={dark} font={WEB} round={14} label={label}>
      <div className="flex h-full flex-col text-[14px] leading-[1.45]">
        {thread ? (
          <div className="flex items-center gap-2 border-b border-[color:var(--st)] px-3 py-2.5">
            <div className="flex items-center gap-0.5 rounded-md py-0.5 pr-1 text-[color:var(--sc)]"><ChevronLeft className="size-4" />Juniper</div>
            <div className="min-w-0 flex-1">
              <div className="truncate font-semibold">{STRIPE.title}</div>
              <div className="text-[12px] text-[color:var(--sc)]">Working · 4 replies</div>
            </div>
            <Maximize2 className="size-4 text-[color:var(--sc)]" /><X className="ml-3 size-4 text-[color:var(--sc)]" />
          </div>
        ) : (
          <div className="flex items-center gap-2.5 border-b border-[color:var(--st)] px-3.5 py-2.5">
            <Mark size={30} />
            <div className="min-w-0 flex-1">
              <div className="font-semibold">Juniper</div>
              <div className="text-[12px] text-[color:var(--sc)]">Your agent · All machines</div>
            </div>
            <Maximize2 className="size-4 text-[color:var(--sc)]" /><X className="ml-3 size-4 text-[color:var(--sc)]" />
          </div>
        )}
        <div className="flex min-h-0 flex-1 flex-col justify-end overflow-hidden px-4 pb-2">
          {thread ? <ThreadBody /> : <MainStream state={state} />}
        </div>
        <div className="px-3.5 pb-3.5"><Composer text={thread ? "Reply in this thread" : "Message Juniper"} /></div>
      </div>
    </Frame>
  )
}

/* ---------- the page ---------- */
const STATES: { state: State; label: string }[] = [
  { state: "answered", label: "1 · Three requests, three threads" },
  { state: "thread", label: "2 · A thread open, the owner replies in it" },
  { state: "merged", label: "3 · Later: “merged” lands in its thread" },
  { state: "asks", label: "4 · Another thread needs a decision" },
]
function Platform({ name, note, C, cols }: any) {
  return (
    <section className="mt-12">
      <h2 className="text-lg font-semibold tracking-tight">{name}</h2>
      <p className="mt-1 text-sm text-muted-foreground">{note}</p>
      {[false, true].map((dark) => (
        <div key={String(dark)} className="mt-5">
          <div className="mb-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">{dark ? "Dark" : "Light"}</div>
          <div className={cx("grid gap-6", cols)}>
            {STATES.map((s) => <C key={s.state} state={s.state} dark={dark} label={s.label} />)}
          </div>
        </div>
      ))}
    </section>
  )
}
export default function AgentThreads() {
  return (
    <main className="mx-auto max-w-[1260px] px-4 py-8 sm:px-6">
      <h1 className="text-2xl font-semibold tracking-tight">Threaded replies in the personal agent's chat</h1>
      <p className="mt-1 text-muted-foreground">One message, three requests: each becomes a task with its own thread, and later news on a task lands in that thread. Mockup with made-up content.</p>

      <div className="mt-6 grid gap-6 rounded-xl border bg-card p-6 text-sm shadow-sm md:grid-cols-2">
        <div>
          <h3 className="font-semibold">How it reads</h3>
          <ul className="mt-2 list-disc space-y-1.5 pl-5 text-muted-foreground">
            <li>The main stream keeps the owner's messages. Under each, one line per task it made: the task's name, its status word and latest update, and the number of replies.</li>
            <li>A tap opens the thread: the one request it came from (the full message a tap away), every reply on that task, and a composer that replies there. The agent gets that reply with the task as its context.</li>
            <li>An update that arrives later on its own goes into its thread. When it changes the task's status (merged and waiting for production, done, blocked, needs a decision), it also shows once at the foot of the stream, under the thread's name, so it is not lost far up the scroll. A tap opens the thread at that reply. Everything else, and replies while the owner talks in a thread, stays inside.</li>
            <li>A thread with replies the owner hasn't seen has its name in bold, and nothing more: no dot or count, as the agent's line already decided (P39.20). “Needs you” is the one status word in colour, the amber herder uses for requests today, and its line may wrap to two.</li>
            <li>Top level: what belongs to no single task. That covers greetings, summaries across tasks, the answer to a message that made no task, and errors.</li>
          </ul>
        </div>
        <div>
          <h3 className="font-semibold">How the agent says where a reply goes</h3>
          <ul className="mt-2 list-disc space-y-1.5 pl-5 text-muted-foreground">
            <li>A new <code>reply</code> tool takes a task id and the text. herder writes it into the agent's turn as a message marked with that task. The turn's own last message stays top level, or is <code>(quiet)</code>.</li>
            <li>The owner's reply in a thread uses the existing <code>reply_to_task</code> command, and is marked with the task too.</li>
            <li>[CONTRACT]: one optional field on a transcript item, the task it belongs to. An older app ignores it and shows one flat stream (frame 5, below).</li>
          </ul>
        </div>
      </div>

      <Platform name="Mac" note="The chat at the window's bottom right, 356 × 580. A thread opens in the same panel, with a back arrow to the stream." C={Mac} cols="sm:grid-cols-2 xl:grid-cols-4" />
      <Platform name="iPhone" note="The chat as a sheet. A thread pushes in the sheet, with Juniper as the back button." C={Phone} cols="sm:grid-cols-2 xl:grid-cols-4" />
      <Platform name="Web" note="The chat at the window's bottom right, as on the Mac." C={Web} cols="sm:grid-cols-2 xl:grid-cols-4" />

      <section className="mt-12">
        <h2 className="text-lg font-semibold tracking-tight">An app from before threads</h2>
        <p className="mt-1 text-sm text-muted-foreground">It doesn't read the new field, so it shows what it shows today: one flat stream.</p>
        <div className="mt-5 grid gap-6 sm:grid-cols-2 lg:grid-cols-3">
          <Mac state="flat" dark={false} label="5 · Older Mac app, the same conversation" />
        </div>
      </section>
    </main>
  )
}
