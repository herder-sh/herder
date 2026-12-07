import SwiftUI

/// A form's field: its label, the control, then either one line of help or, once something is
/// wrong, the error in its place, in the danger colour, beside an icon. Put a `TextInput`,
/// `Picker` or `Toggle` in it.
///
/// Do: a short noun label ("Name", "Endpoint"), help that says what the value does or its
/// format. Don't: a placeholder as the only label, help longer than a line (use an
/// `InfoButton` in `label`), or an error that does not say how to fix it.
struct FormField<Control: View>: View {
    let label: String
    var help = ""
    var error = ""
    /// Marks the label "Optional", for the rare field that may be left blank.
    var optional = false
    @ViewBuilder var control: Control

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p6) {
            HStack(spacing: Space.p6) {
                // A label can name the thing, as "Type trash-can-01 to confirm" does.
                NameText(text: label)
                if optional { Text("Optional").font(Theme.meta).foregroundStyle(Theme.tertiary) }
            }
            control.environment(\.fieldInvalid, !error.isEmpty)
            if !error.isEmpty {
                Label(error, systemImage: "exclamationmark.circle.fill")
                    .labelStyle(FieldMessageLabel())
                    .font(Theme.meta)
                    .foregroundStyle(Theme.danger)
                    .fixedSize(horizontal: false, vertical: true)
            } else if !help.isEmpty {
                Text(LocalizedStringKey(help)).font(Theme.meta).foregroundStyle(Theme.tertiary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

private struct FieldMessageLabel: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p4) {
            configuration.icon
            configuration.title
        }
    }
}

extension EnvironmentValues {
    /// Whether the field this control is in shows an error, so its box draws a danger border.
    @Entry var fieldInvalid = false
}

/// A text input: a 1 pt bordered box, md high, that rings in the accent while focused and in
/// danger while its `FormField` has an error. `mono` for ids, paths, keys and commands;
/// `secure` for a key or password.
struct TextInput: View {
    let placeholder: String
    @Binding var text: String
    var mono = false
    var lines: ClosedRange<Int> = 1...1
    /// Typed hidden, as a key or password is.
    var secure = false
    @FocusState private var focused: Bool
    @Environment(\.fieldInvalid) private var invalid

    var body: some View {
        Group {
            if secure {
                SecureField(placeholder, text: $text, prompt: prompt)
            } else {
                TextField(placeholder, text: $text, prompt: prompt,
                          axis: lines.upperBound > 1 ? .vertical : .horizontal)
            }
        }
        .textFieldStyle(.plain)
        .font(mono ? Theme.mono : Theme.body)
        .foregroundStyle(Theme.text)
        .lineLimit(lines)
        .autocorrectionDisabled()
        #if os(iOS)
        .textInputAutocapitalization(.never)
        #endif
        .focused($focused)
        .padding(.horizontal, Space.p8)
        .padding(.vertical, Space.p4)
        .frame(minHeight: ControlHeight.md)
        .surface(radius: Radius.sm, fill: Theme.field, border: invalid ? Theme.danger : focused ? Theme.accent : Theme.strokeStrong)
        .overlay {
            // The focus ring, outside the border, as the system draws one.
            if focused {
                RoundedRectangle(cornerRadius: Radius.sm + 2)
                    .strokeBorder((invalid ? Theme.danger : Theme.accent).opacity(0.3), lineWidth: 3)
                    .padding(-3)
            }
        }
        .animation(Motion.quick, value: focused)
    }

    /// The placeholder in tertiary: the field's `Theme.text` style would otherwise draw it as
    /// dark as typed text.
    private var prompt: Text {
        Text(placeholder).foregroundStyle(Theme.tertiary)
    }
}

// MARK: - Thin wrappers. New code uses `FormField` and `TextInput`.

/// A labelled form field with a hint: a `FormField`.
struct Field<Control: View>: View {
    let label: String
    var hint = ""
    @ViewBuilder var control: Control

    var body: some View {
        FormField(label: label, help: hint) { control }
    }
}

/// A text input: a `TextInput`.
struct InputBox: View {
    let placeholder: String
    @Binding var text: String
    var mono = false
    var lines: ClosedRange<Int> = 1...1
    var secure = false

    var body: some View {
        TextInput(placeholder: placeholder, text: $text, mono: mono, lines: lines, secure: secure)
    }
}
