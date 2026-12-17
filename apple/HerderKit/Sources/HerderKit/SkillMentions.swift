import Herder
import SwiftUI

/// `$` skill mentions in the composer: typing `$` at the caret opens a picker of the session's
/// skills, and the one chosen goes in as `$name`, which the adapters rewrite for each provider.
/// Where the caret is not known (the Mac's text view, whose chips are not the text's
/// characters), it is taken to be at the end.
enum SkillMention {
    /// The skill name being typed before `caret`, a UTF-16 offset into `text` (`nil`, its end):
    /// what follows the `$` that starts the word ending there; `nil` when that word is no
    /// mention. Text right after the caret, as a kept draft is when the caret is before it, is
    /// left alone.
    static func query(in text: String, caret: Int? = nil) -> String? {
        let before = split(text, at: caret).0
        let start = before.lastIndex(where: \.isWhitespace).map(before.index(after:)) ?? before.startIndex
        let word = before[start...]
        guard word.first == "$" else { return nil }
        let name = word.dropFirst()
        guard name.allSatisfy({ $0.isASCII && ($0.isLowercase || $0.isNumber || $0 == "-") }) else { return nil }
        return String(name)
    }

    /// The skills `query` picks: those whose name starts with it, then those that hold it,
    /// each by name.
    static func matches(_ query: String, in skills: [SessionSkill]) -> [SessionSkill] {
        let named = unique(skills).sorted { $0.name < $1.name }
        guard !query.isEmpty else { return named }
        return named.filter { $0.name.hasPrefix(query) }
            + named.filter { !$0.name.hasPrefix(query) && $0.name.contains(query) }
    }

    /// `text` with the mention being typed before `caret` completed to `name`, a space after it
    /// unless one follows already, and the caret after that space.
    static func complete(_ text: String, with name: String, caret: Int? = nil) -> (text: String, caret: Int) {
        guard let query = query(in: text, caret: caret) else { return (text, caret ?? text.utf16.count) }
        let (before, after) = split(text, at: caret)
        let spaced = after.first?.isWhitespace == true ? "" : " "
        let head = before.dropLast(query.count + 1) + "$\(name)" + spaced
        return (head + after, head.utf16.count + (spaced.isEmpty ? 1 : 0))
    }

    /// `text` before and after `caret`, a UTF-16 offset; `nil` is its end.
    private static func split(_ text: String, at caret: Int?) -> (Substring, Substring) {
        guard let caret else { return (text[...], "") }
        let index = String.Index(utf16Offset: min(max(caret, 0), text.utf16.count), in: text)
        return (text[..<index], text[index...])
    }

    /// The skills `text` mentions, in the order it first does.
    static func mentioned(in text: String, skills: [SessionSkill]) -> [SessionSkill] {
        let byName = Dictionary(unique(skills).map { ($0.name, $0) }, uniquingKeysWith: { first, _ in first })
        var seen: [String] = []
        for (_, token) in PromptText.tokens(in: text, skills: Set(byName.keys)) where token.kind == .skill {
            if !seen.contains(token.name) { seen.append(token.name) }
        }
        return seen.compactMap { byName[$0] }
    }

    /// `text` without its mentions of `name`, each with the space after it.
    static func remove(_ name: String, from text: String) -> String {
        var out = ""
        var rest = text.startIndex
        for (range, token) in PromptText.tokens(in: text, skills: [name]) where token.kind == .skill {
            out += text[rest..<range.lowerBound]
            rest = range.upperBound
            if rest < text.endIndex && text[rest] == " " { rest = text.index(after: rest) }
        }
        return out + text[rest...]
    }

    /// One skill per name: a project skill of the same name as a library one is the one
    /// the agent gets, as its CLI prefers it.
    private static func unique(_ skills: [SessionSkill]) -> [SessionSkill] {
        var byName: [String: SessionSkill] = [:]
        for skill in skills where byName[skill.name]?.source != .project {
            byName[skill.name] = skill
        }
        return Array(byName.values)
    }
}

extension SessionSkill {
    /// Where it comes from, as the picker and chips say it.
    var sourceLabel: String {
        switch source {
        case .library: "Library"
        case .project: "Project"
        case .account: "Account"
        }
    }
}

extension Fleet {
    /// The skills a session's agent may use, as its machine lists them.
    func skills(of key: SessionKey) -> [SessionSkill] {
        machines.first { $0.hostId == key.hostId }?.sessionSkills[key.sessionId] ?? []
    }

    /// The skills a new session on a machine gets: the library skills enabled there, and
    /// those in the config dir of `account`, the account it starts on.
    func draftSkills(on hostId: HostId, account: AccountId?) -> [SessionSkill] {
        let status = machines.first { $0.hostId == hostId }?.skills
        let library = (status?.skills ?? []).filter(\.enabled).map {
            SessionSkill(name: $0.name, description: $0.description, source: .library, path: nil)
        }
        let own = status?.accounts.first { $0.accountId == account }?.skills ?? []
        return library + own
    }
}

/// The skills a `$` mention being typed picks, above the prompt; the first is what Return
/// chooses.
// screen: skill-picker
struct SkillPicker: View {
    let skills: [SessionSkill]
    let choose: (SessionSkill) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p2) {
            ForEach(Array(skills.enumerated()), id: \.element) { index, skill in
                Button { choose(skill) } label: {
                    HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                        Text("$\(skill.name)").font(Theme.mono.weight(.medium)).foregroundStyle(Theme.text)
                            .lineLimit(1).layoutPriority(1)
                        Text(skill.description).font(Theme.meta).foregroundStyle(Theme.tertiary).lineLimit(1)
                        Spacer(minLength: Space.p8)
                        Text(skill.sourceLabel).font(Theme.caption).foregroundStyle(Theme.tertiary)
                    }
                    .padding(.horizontal, Space.p8)
                    .frame(maxWidth: .infinity, minHeight: ControlHeight.md, alignment: .leading)
                    .background(index == 0 ? Theme.hover : .clear, in: .rect(cornerRadius: Radius.sm))
                    .contentShape(.rect)
                    .hitTarget()
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("skill-option-\(skill.name)")
            }
        }
        .padding(Space.p4)
        // A container of its own: without it the identifier replaces each option's.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("skill-picker")
    }
}

/// The skills the prompt mentions, as chips with their description; on iPhone and iPad, whose
/// text view shows the mentions as typed.
struct SkillStrip: View {
    let skills: [SessionSkill]
    let remove: (SessionSkill) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.p8) {
                ForEach(skills, id: \.self) { skill in
                    HStack(spacing: Space.p6) {
                        SwiftUI.Image(systemName: "book.closed").imageScale(.small).foregroundStyle(Theme.secondary)
                        Text("$\(skill.name)").font(Theme.monoSmall.weight(.medium)).foregroundStyle(Theme.text)
                        Text(skill.description).font(Theme.meta).foregroundStyle(Theme.tertiary).lineLimit(1)
                            .frame(maxWidth: 220, alignment: .leading)
                        Button { remove(skill) } label: {
                            SwiftUI.Image(systemName: "xmark.circle.fill").foregroundStyle(Theme.tertiary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Remove \(skill.name)")
                    }
                    .padding(.horizontal, Space.p8)
                    .frame(minHeight: ControlHeight.sm)
                    .surface(radius: Radius.sm, fill: Theme.raised)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("skill-chip-\(skill.name)")
                }
            }
            .padding(.horizontal, Space.p16)
            .padding(.top, Space.p12)
        }
    }
}
