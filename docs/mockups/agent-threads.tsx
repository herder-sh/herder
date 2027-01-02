// Mockup of replies that quote what they answer, in the personal agent's chat. Made-up data;
// not built into any app. Open it with `herder artifact preview docs/mockups/agent-threads.tsx`.
import React, { useLayoutEffect, useRef, useState } from "react"
import { ArrowUp, ChevronLeft, Copy, CornerUpLeft, Maximize2, Plus, SquareCheck, X, Wifi, BatteryFull, Signal } from "lucide-react"

/* ---------- herder's own tokens (Theme.swift), as in agent-line.tsx ---------- */
const DARK = { cd: "#1c1c1e", pn: "#000000", sh: "#2c2c2e", st: "#38383a", tx: "#f2f2f7", sc: "#a1a1a6", tr: "#7c7c80", ac: "#0a84ff", bb: "#2c2c2e", hl: "rgba(255,255,255,.08)", mn: "#2c2c2e", fl: "0 8px 28px rgba(0,0,0,.6)" }
const LIGHT = { cd: "#ffffff", pn: "#f2f2f7", sh: "#f2f2f7", st: "#dcdce2", tx: "#1d1d1f", sc: "#5f5f64", tr: "#8a8a8e", ac: "#007aff", bb: "#e9e9eb", hl: "rgba(0,0,0,.05)", mn: "#f6f6f6", fl: "0 8px 28px rgba(0,0,0,.18)" }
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
            className="absolute left-0 top-0 bg-[color:var(--cd)] text-[13px] leading-[1.38] text-[color:var(--tx)]">{children}</div>
        </div>
      )}
      <figcaption className="mt-2 text-center text-xs text-muted-foreground">{label}</figcaption>
    </figure>
  )
}

/* ---------- the made-up conversation ---------- */
const NB = "billing‑api"
const REQ = {
  invites: "Some invite emails land in spam, can you look?",
  stripe: `Bump the Stripe SDK to v15 in ${NB}.`,
  trial: "What did we decide on the trial length for the pricing page?",
}
/** The part of the message each reply answers, as the agent passes it. */
const PART = {
  invites: "invite emails land in spam",
  stripe: `Stripe SDK to v15 in ${NB}`,
  trial: "trial length for the pricing page",
}
const ROOT = ["Morning! Three things:", `1. ${REQ.invites}`, `2. ${REQ.stripe}`, `3. ${REQ.trial}`]
const OPEN = "PR #418 is open; checks are running."
const SHIP = "Once it's on staging, ship it to production with tonight's release."

/* ---------- pieces of the chat ---------- */
function Mark({ size = 26 }: any) {
  return <div style={{ width: size, height: size, fontSize: size * 0.5 }} className="flex shrink-0 items-center justify-center rounded-full bg-[color:var(--ac)] font-semibold text-white">J</div>
}
function Time({ children }: any) {
  return <div className="pb-0.5 pt-2 text-center text-[11px] font-medium text-[color:var(--tr)]">{children}</div>
}
/** What a reply answers, at the top of its bubble: a neutral rule, who said it, one line. A tap goes to it. */
function Quote({ who, text, mine }: { who: string; text: string; mine?: boolean }) {
  return (
    <div className={cx("mb-1 border-l-2 pl-2", mine ? "border-white/80" : "border-[color:var(--tr)]")}>
      <div className={cx("text-[11.5px] font-medium", mine ? "text-white/90" : "text-[color:var(--tr)]")}>{who}</div>
      <div className={cx("line-clamp-1 text-[12px]", mine ? "text-white/90" : "text-[color:var(--sc)]")}>{text}</div>
    </div>
  )
}
function Mine({ lines, quote, count }: { lines: string[]; quote?: string; count?: number }) {
  return (
    <div className="flex flex-col items-end">
      <div className="max-w-[80%] rounded-[18px] bg-[color:var(--ac)] px-3 py-[7px] text-white">
        {quote && <Quote who="Juniper" text={quote} mine />}
        {lines.map((l, i) => <div key={i}>{l}</div>)}
      </div>
      {count != null && <div className="mr-2 mt-1 text-[11px] text-[color:var(--tr)]">{count} {count === 1 ? "reply" : "replies"}</div>}
    </div>
  )
}
function Theirs({ quote, children, swiped, hover, selected, menu, after, below }: any) {
  return (
    <div>
    <div className="relative flex items-center">
      {swiped && <div className="absolute left-1.5 flex size-7 items-center justify-center"><CornerUpLeft className="size-5 text-[color:var(--sc)]" /></div>}
      <div className={cx("max-w-[80%] rounded-[18px] bg-[color:var(--bb)] px-3 py-[7px]", quote && "min-w-[62%]", swiped && "translate-x-[44px]", selected && "ring-2 ring-[color:var(--ac)]")}>
        {quote && <Quote who="You" text={quote} />}
        <div>{children}</div>
        {after}
      </div>
      {hover && (
        <div className="ml-1.5 flex items-center gap-0.5 rounded-lg border border-[color:var(--st)] bg-[color:var(--cd)] p-0.5 shadow-sm">
          <div className="relative flex size-7 items-center justify-center rounded-md bg-[color:var(--hl)]"><CornerUpLeft className="size-4 text-[color:var(--tx)]" /><div className="absolute -top-7 whitespace-nowrap rounded-md bg-[color:var(--tx)] px-1.5 py-0.5 text-[11px] text-[color:var(--cd)]">Reply</div></div>
          <div className="flex size-7 items-center justify-center"><Copy className="size-3.5 text-[color:var(--sc)]" /></div>
        </div>
      )}
      {menu}
    </div>
    {below}
    </div>
  )
}
/** The Mac's context menu on an agent message. */
function MacMenu() {
  const Item = ({ icon: I, children, on, keys }: any) => (
    <div className={cx("flex items-center gap-2 rounded-[5px] px-2 py-[3px]", on && "bg-[color:var(--ac)] text-white")}><I className="size-3.5" />{children}<span className={cx("ml-auto", on ? "text-white/80" : "text-[color:var(--tr)]")}>{keys}</span></div>
  )
  return (
    <div style={{ boxShadow: "var(--fl)" }} className="absolute bottom-[14px] left-[150px] z-10 w-[176px] rounded-[9px] border border-[color:var(--st)] bg-[color:var(--mn)] p-[5px] text-[13px]">
      <Item icon={CornerUpLeft} on keys="⌘R">Reply</Item>
      <Item icon={Copy} keys="⌘C">Copy</Item>
      <div className="mx-2 my-1 h-px bg-[color:var(--st)]" />
      <Item icon={SquareCheck}>Show task</Item>
    </div>
  )
}
function Composer({ text, typed, reply, tight }: any) {
  return (
    <div className={cx("rounded-[16px] border border-[color:var(--st)] bg-[color:var(--cd)]", tight ? "px-3 py-2" : "px-3.5 py-2.5")}>
      {reply && (
        <div className="mb-2 flex items-center gap-2 border-b border-[color:var(--st)] pb-2">
          <CornerUpLeft className="size-4 shrink-0 text-[color:var(--sc)]" />
          <div className="min-w-0 flex-1 border-l-2 border-[color:var(--tr)] pl-2">
            <div className="text-[11.5px] font-semibold text-[color:var(--sc)]">Replying to Juniper</div>
            <div className="truncate text-[12px] text-[color:var(--sc)]">{reply}</div>
          </div>
          <X className="size-4 shrink-0 text-[color:var(--tr)]" />
        </div>
      )}
      <div className={typed ? "" : "text-[color:var(--tr)]"}>{typed ?? text}</div>
      <div className="mt-2 flex items-center">
        <Plus className="size-4 text-[color:var(--sc)]" />
        <div className={cx("ml-auto flex size-6 items-center justify-center rounded-full", typed ? "bg-[color:var(--ac)]" : "bg-[color:var(--st)]")}><ArrowUp className={cx("size-3.5", typed ? "text-white" : "text-[color:var(--sc)]")} /></div>
      </div>
    </div>
  )
}

/* ---------- what each state shows ---------- */
type State = "answered" | "reply" | "merged" | "asks" | "thread" | "flat"
type Platform = "mac" | "phone" | "web"
function Stream({ state, on }: { state: State; on: Platform }) {
  const n = { answered: 3, reply: 4, merged: 5, asks: 6, thread: 6, flat: 0 }[state]
  const later = state === "merged" || state === "asks"
  const replying = state === "reply"
  return (
    <div className="flex flex-col gap-[7px]">
      {(state !== "answered" || on === "phone") && <>
        <Time>Yesterday 22:40</Time>
        <Theirs>Tonight's release went out. Nothing is waiting for you.</Theirs>
      </>}
      <Time>Today 9:12</Time>
      <Mine lines={ROOT} count={n} />
      <Theirs quote={PART.invites}>On it. A helper is checking the headers of a few invites that landed in spam.</Theirs>
      <Theirs quote={PART.stripe}>On it. A helper is upgrading {NB} to v15. The webhook signature check changed, so it updates that too.</Theirs>
      <Theirs quote={PART.trial}>14 days. We decided it on 3 December; it's in the pricing spec.</Theirs>
      {state !== "answered" && <>
        <Time>9:31</Time>
        <Theirs quote={PART.stripe} swiped={replying && on === "phone"} hover={replying && on === "web"}
          selected={replying && on === "mac"} menu={replying && on === "mac" ? <MacMenu /> : null}>{OPEN}</Theirs>
      </>}
      {later && <>
        <Mine lines={[SHIP]} quote={OPEN} />
        <Theirs quote={SHIP}>Will do. I'll hold it for the 18:00 release.</Theirs>
        <Time>11:05</Time>
        <Theirs quote={PART.stripe}>Merged #418 and deployed to staging. Production goes out with the 18:00 release.</Theirs>
      </>}
      {state === "asks" && <>
        <Time>11:40</Time>
        <Theirs quote={PART.invites} below={<Choices />}>{CHOICE}</Theirs>
      </>}
    </div>
  )
}
const CHOICE = "One choice for you: should invites come from acme.com or mail.acme.com? mail.acme.com keeps them apart from marketing mail."
/** A question's choices, as plain buttons under its bubble until one is chosen. */
function Choices() {
  return (
    <div className="mt-1.5 flex w-[80%] gap-1.5">
      {["acme.com", "mail.acme.com"].map((c) => <div key={c} className="flex-1 rounded-[10px] border border-[color:var(--st)] py-[5px] text-center text-[12.5px] font-medium text-[color:var(--ac)]">{c}</div>)}
    </div>
  )
}
/** The replies to one message of the owner's, on their own, as Telegram's comments and iMessage's replies show. */
function Thread() {
  return (
    <div className="flex flex-col gap-[7px]">
      <Mine lines={ROOT} />
      <div className="py-1 text-center text-[11px] text-[color:var(--tr)]">6 replies</div>
      <Theirs quote={PART.invites}>On it. A helper is checking the headers of a few invites that landed in spam.</Theirs>
      <Theirs quote={PART.stripe}>On it. A helper is upgrading {NB} to v15. The webhook signature check changed, so it updates that too.</Theirs>
      <Theirs quote={PART.trial}>14 days. We decided it on 3 December; it's in the pricing spec.</Theirs>
      <Time>9:31</Time>
      <Theirs quote={PART.stripe}>{OPEN}</Theirs>
      <Time>11:05</Time>
      <Theirs quote={PART.stripe}>Merged #418 and deployed to staging. Production goes out with the 18:00 release.</Theirs>
      <Time>11:40</Time>
      <Theirs quote={PART.invites} below={<Choices />}>{CHOICE}</Theirs>
    </div>
  )
}
/** What an app from before this shows: the same messages, with no quotes. */
function Flat() {
  return (
    <div className="flex flex-col gap-[7px]">
      <Time>Today 9:12</Time>
      <Mine lines={ROOT} />
      <Theirs>On it. A helper is checking the headers of a few invites that landed in spam.</Theirs>
      <Theirs>On it. A helper is upgrading {NB} to v15. The webhook signature check changed, so it updates that too.</Theirs>
      <Theirs>14 days. We decided it on 3 December; it's in the pricing spec.</Theirs>
      <Time>9:31</Time>
      <Theirs>{OPEN}</Theirs>
      <Mine lines={[SHIP]} />
      <Theirs>Will do. I'll hold it for the 18:00 release.</Theirs>
      <Time>11:05</Time>
      <Theirs>Merged #418 and deployed to staging. Production goes out with the 18:00 release.</Theirs>
    </div>
  )
}
function Body({ state, on }: { state: State; on: Platform }) {
  return state === "thread" ? <Thread /> : state === "flat" ? <Flat /> : <Stream state={state} on={on} />
}
const composerOf = (state: State) => state === "reply" ? { reply: OPEN, typed: SHIP } : { text: state === "thread" ? "Reply to your message" : "Message Juniper" }

/* ---------- Mac: the chat at the window's bottom right, 356 × 580 ---------- */
function Mac({ state, dark, label }: { state: State; dark: boolean; label: string }) {
  const thread = state === "thread"
  return (
    <Frame w={356} h={580} dark={dark} label={label}>
      <div className="flex h-full flex-col">
        <div className="flex items-center gap-2.5 border-b border-[color:var(--st)] px-3 py-2">
          {thread ? <div className="-ml-1 flex items-center text-[color:var(--ac)]"><ChevronLeft className="size-[18px]" />Juniper</div> : <Mark />}
          <div className="min-w-0 flex-1">
            <div className="font-semibold">{thread ? "Replies" : "Juniper"}</div>
            <div className="text-[11px] text-[color:var(--sc)]">{thread ? "To your message at 9:12" : "Your agent · All machines"}</div>
          </div>
          <Maximize2 className="size-3.5 text-[color:var(--sc)]" /><X className="ml-2.5 size-4 text-[color:var(--sc)]" />
        </div>
        <div className={cx("flex min-h-0 flex-1 flex-col overflow-hidden px-3 pb-2", thread ? "justify-start pt-2" : "justify-end")}><Body state={state} on="mac" /></div>
        <div className="px-3 pb-3"><Composer {...composerOf(state)} tight /></div>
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
        <div className="mt-2 flex min-h-0 flex-1 flex-col rounded-t-[12px] bg-[color:var(--cd)] text-[15.5px] leading-[1.36]">
          <div className="mx-auto mt-1.5 h-[5px] w-9 rounded-full bg-[color:var(--st)]" />
          {thread ? (
            <div className="relative flex items-center border-b border-[color:var(--st)] px-2 pb-2.5 pt-2">
              <div className="flex items-center"><ChevronLeft className="size-6 text-[color:var(--ac)]" /><span className="text-[color:var(--ac)]">Juniper</span></div>
              <div className="absolute inset-x-[104px] text-center">
                <div className="font-semibold">Replies</div>
                <div className="text-[12px] text-[color:var(--sc)]">To your message at 9:12</div>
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
          <div className={cx("flex min-h-0 flex-1 flex-col overflow-hidden px-3 pb-2", thread ? "justify-start pt-2" : "justify-end")}><div className="[&_.text-\[11px\]]:text-[12px] [&_.text-\[11\.5px\]]:text-[13px] [&_.text-\[12px\]]:text-[13.5px]"><Body state={state} on="phone" /></div></div>
          <div className="px-3 pb-2"><Composer {...composerOf(state)} /></div>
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
      <div className="flex h-full flex-col text-[14px] leading-[1.42]">
        <div className="flex items-center gap-2.5 border-b border-[color:var(--st)] px-3.5 py-2.5">
          {thread ? <div className="flex items-center gap-0.5 text-[color:var(--sc)]"><ChevronLeft className="size-4" />Juniper</div> : <Mark size={30} />}
          <div className="min-w-0 flex-1">
            <div className="font-semibold">{thread ? "Replies" : "Juniper"}</div>
            <div className="text-[12px] text-[color:var(--sc)]">{thread ? "To your message at 9:12" : "Your agent · All machines"}</div>
          </div>
          <Maximize2 className="size-4 text-[color:var(--sc)]" /><X className="ml-3 size-4 text-[color:var(--sc)]" />
        </div>
        <div className={cx("flex min-h-0 flex-1 flex-col overflow-hidden px-3.5 pb-2", thread ? "justify-start pt-2" : "justify-end")}><Body state={state} on="web" /></div>
        <div className="px-3.5 pb-3.5"><Composer {...composerOf(state)} /></div>
      </div>
    </Frame>
  )
}

/* ---------- the page ---------- */
const STATES: { state: State; label: string }[] = [
  { state: "answered", label: "1 · Three requests, three replies, each quoting its request" },
  { state: "reply", label: "2 · The owner replies to one agent message" },
  { state: "merged", label: "3 · Later: “merged” arrives quoting its request" },
  { state: "asks", label: "4 · Later: a decision, quoting its request" },
  { state: "thread", label: "5 · A tap on “6 replies”: all that answered the message" },
]
const HOW: Record<Platform, string> = {
  mac: "The chat at the window's bottom right. Right-click an agent message → Reply (frame 2), or ⌘R on the selected one.",
  phone: "The chat as a sheet. Swipe an agent message right to reply (frame 2), or long-press → Reply.",
  web: "The chat at the window's bottom right. Hovering a message shows Reply and Copy beside it (frame 2).",
}
function PlatformRows({ name, on, C }: any) {
  return (
    <section className="mt-12">
      <h2 className="text-lg font-semibold tracking-tight">{name}</h2>
      <p className="mt-1 text-sm text-muted-foreground">{HOW[on as Platform]}</p>
      {[false, true].map((dark) => (
        <div key={String(dark)} className="mt-5">
          <div className="mb-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">{dark ? "Dark" : "Light"}</div>
          <div className="grid gap-6 sm:grid-cols-2 lg:grid-cols-3 2xl:grid-cols-5">
            {STATES.map((s) => <C key={s.state} state={s.state} dark={dark} label={s.label} />)}
          </div>
        </div>
      ))}
    </section>
  )
}
export default function AgentReplies() {
  return (
    <main className="mx-auto max-w-[1260px] px-4 py-8 sm:px-6 2xl:max-w-[1900px]">
      <h1 className="text-2xl font-semibold tracking-tight">Replies that quote what they answer, in the personal agent's chat</h1>
      <p className="mt-1 text-muted-foreground">As in Telegram and Messenger: one message with three requests gets three replies, each quoting the request it answers, and later news on a request arrives quoting it too. Mockup with made-up content.</p>

      <div className="mt-6 grid gap-6 rounded-xl border bg-card p-6 text-sm shadow-sm md:grid-cols-2">
        <div>
          <h3 className="font-semibold">How it reads</h3>
          <ul className="mt-2 list-disc space-y-1.5 pl-5 text-muted-foreground">
            <li>Bubbles: the owner's on the right, the agent's on the left, one stream in time order.</li>
            <li>An agent reply about a request quotes it at the top of its bubble: “You” and the words of the request it answers (Telegram's partial quote), on one line, behind a thin grey rule. A tap on the quote scrolls to the original message and highlights it for a moment.</li>
            <li>An update hours later (merged, blocked, needs a decision) arrives at the bottom as a new reply that quotes the same request, so the link is in view.</li>
            <li>A decision's choices are plain buttons under its bubble, there until one is chosen. The choice is sent as the owner's reply, quoting the question.</li>
            <li>The owner replies to any agent message with a swipe (iPhone), right-click → Reply or ⌘R (Mac), or the hover button (web). The composer shows what they are replying to, and the sent bubble quotes it.</li>
            <li>Under a message that got replies, a quiet “6 replies”. A tap shows the message with only its replies (frame 5), like iMessage's replies and Telegram's comments; what is written there replies to that message.</li>
            <li>No quote: greetings, summaries across tasks, and answers to a message that made no task.</li>
          </ul>
        </div>
        <div>
          <h3 className="font-semibold">How the agent says what it answers</h3>
          <ul className="mt-2 list-disc space-y-1.5 pl-5 text-muted-foreground">
            <li>A new <code>reply</code> tool: the text, and what it answers, either a message's id or a task's. For a task, herder quotes the owner's message the task came from.</li>
            <li>The agent passes the part of that message it answers. herder keeps it only when it really is in the message, and quotes the message's start otherwise.</li>
            <li>The owner's reply to an agent message carries that message's id. The agent gets the quoted text with it. When that message was about a task, the reply joins the task.</li>
            <li>[CONTRACT]: an optional “reply to” on a transcript item (a message id and the quoted part), and on sending a prompt. An app from before this ignores it and shows the same bubbles without quotes (frame 6).</li>
          </ul>
        </div>
      </div>

      <PlatformRows name="Mac" on="mac" C={Mac} />
      <PlatformRows name="iPhone" on="phone" C={Phone} />
      <PlatformRows name="Web" on="web" C={Web} />

      <section className="mt-12">
        <h2 className="text-lg font-semibold tracking-tight">An app from before this</h2>
        <p className="mt-1 text-sm text-muted-foreground">It doesn't read the new field: the same messages, in the same order, without quotes.</p>
        <div className="mt-5 grid gap-6 sm:grid-cols-2 lg:grid-cols-3 2xl:grid-cols-5">
          <Mac state="flat" dark={false} label="6 · Older Mac app, the same conversation" />
        </div>
      </section>
    </main>
  )
}
