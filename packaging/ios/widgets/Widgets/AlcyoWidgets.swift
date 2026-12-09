// Alcyo's widget extension (AlcyoWidgets.appex, inside Alcyo.app/PlugIns): the Live Activity the Lock Screen and
// Notification Center show while the app listens, and the Control Center control that starts and stops it
// (iPadOS 18+). What they share with the app, the attributes and the intents, is crates/ui/apple/listening.swift.
//
// Drawn as promo/mockup/float-1205 (C1) has it, in the app's palette (crates/ui/src/theme.rs): on the paper card,
// the mark and the meeting's name, the latest line, then listening or paused with its dot and the running time on
// the left and Pause / Resume and Stop listening on the right (and, while the board waits for the app, a word that
// it will catch up then). The strings are the app's `widget-` messages (strings.py).

import ActivityKit
import AppIntents
import SwiftUI
import UIKit
import WidgetKit

@main
struct AlcyoWidgets: WidgetBundle {
    var body: some Widget {
        ListeningLiveActivity()
        if #available(iOS 18.0, *) {
            ListenControl()
        }
    }
}

/// The app's colours, light and dark: `paper`, `text`, `muted`, `recording` and the soft fills of theme.rs. Chosen
/// by the view's colour scheme rather than as dynamic UIColors: a Live Activity is drawn ahead of time and archived,
/// where a UIColor's provider is not asked again for the Lock Screen's appearance.
struct Palette {
    let dark: Bool

    init(_ scheme: ColorScheme) {
        dark = scheme == .dark
    }

    private func pick(_ light: UInt32, _ darkHex: UInt32) -> Color {
        let hex = dark ? darkHex : light
        return Color(red: Double((hex >> 16) & 0xff) / 255, green: Double((hex >> 8) & 0xff) / 255, blue: Double(hex & 0xff) / 255)
    }

    var paper: Color { pick(0xFBFBF9, 0x1A1A1A) }
    var text: Color { pick(0x111111, 0xF2F2F2) }
    var muted: Color { pick(0x555555, 0xB4B4B4) }
    var recording: Color { pick(0xE8432A, 0xFF5A36) }
    var quiet: Color { pick(0x999999, 0x8A8A8A) }
    var button: Color { pick(0xECECEC, 0x2E2E2E) }
    var stopFill: Color { pick(0xFDE8E4, 0x3D1D16) }
    /// The mark's orange, as the app icon draws it.
    static let mark = Color(red: 0xE2 / 255, green: 0x51 / 255, blue: 0x2A / 255)
}

/// Alcyo's mark: the one stroke of the icon, on a white tile.
struct Mark: View {
    var size: CGFloat = 24

    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.27, style: .continuous)
            .fill(Color.white)
            .overlay(RoundedRectangle(cornerRadius: size * 0.27, style: .continuous).stroke(Color.black.opacity(0.15), lineWidth: 0.5))
            .overlay(Stroke().stroke(Palette.mark, style: StrokeStyle(lineWidth: size * 0.12, lineCap: .round, lineJoin: .round)).padding(size * 0.14))
            .frame(width: size, height: size)
    }

    /// M5 21 C7 12 12 4 15 5 c3 1 -2 10 -6 11 c-3 1 0 -5 12 -1, on a 24-point square.
    struct Stroke: Shape {
        func path(in rect: CGRect) -> Path {
            let k = min(rect.width, rect.height) / 24
            func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: rect.minX + x * k, y: rect.minY + y * k) }
            var path = Path()
            path.move(to: p(5, 21))
            path.addCurve(to: p(15, 5), control1: p(7, 12), control2: p(12, 4))
            path.addCurve(to: p(9, 16), control1: p(18, 6), control2: p(13, 15))
            path.addCurve(to: p(21, 15), control1: p(6, 17), control2: p(9, 11))
            return path
        }
    }
}

/// How long it has listened: counting on by itself while listening (no update needed), still while paused or
/// stopped. In a frame of its own width: a timer's text is as wide as the longest time its range can show, so the
/// range ends a day on, not at Date.distantFuture, whose width pushed everything after the title off the Lock Screen
/// card (TestFlight, 2026-12-06).
struct Elapsed: View {
    let state: ListeningAttributes.ContentState
    let running: Bool
    var width: CGFloat = 64

    var body: some View {
        Group {
            if running {
                Text(timerInterval: state.startedAt...state.startedAt.addingTimeInterval(24 * 3600), countsDown: false, showsHours: true)
            } else {
                Text(Duration.seconds(state.elapsed.rounded(.down)).formatted(.time(pattern: state.elapsed >= 3600 ? .hourMinuteSecond : .minuteSecond)))
            }
        }
        .font(.system(size: 14, weight: .medium).monospacedDigit())
        .lineLimit(1)
        .frame(width: width, alignment: .leading)
    }
}

/// Listening or paused: the dot, the word, the time.
struct Status: View {
    let state: ListeningAttributes.ContentState
    let stale: Bool
    let ink: Palette

    private var running: Bool { !state.paused && !stale }

    private var word: LocalizedStringKey {
        stale ? "widget-stopped" : state.paused ? "widget-paused" : "widget-listening"
    }

    var body: some View {
        HStack(spacing: 6) {
            Circle()
                .fill(running ? ink.recording : ink.quiet)
                .frame(width: 8, height: 8)
                .background(Circle().fill(running ? ink.recording.opacity(0.2) : .clear).frame(width: 14, height: 14))
                .frame(width: 14, height: 14)
            Text(word)
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(running ? ink.text : ink.muted)
                .lineLimit(1)
                .fixedSize()
            if !stale {
                Elapsed(state: state, running: running)
                    .foregroundStyle(ink.muted)
            }
        }
    }
}

/// The meeting's name, or "Meeting".
struct Title: View {
    let state: ListeningAttributes.ContentState

    var body: some View {
        if state.title.isEmpty { Text("widget-untitled") } else { Text(state.title) }
    }
}

/// Pause or Resume, and Stop, as App Intents the system performs in the app's process (listening.swift).
struct Controls: View {
    let state: ListeningAttributes.ContentState
    let stale: Bool
    let ink: Palette

    var body: some View {
        HStack(spacing: 8) {
            if !stale {
                if state.paused {
                    Button(intent: ResumeListeningIntent()) { Label("widget-resume", systemImage: "play.fill") }
                        .buttonStyle(Pill(fill: ink.button, ink: ink.text))
                } else {
                    Button(intent: PauseListeningIntent()) { Label("widget-pause", systemImage: "pause.fill") }
                        .buttonStyle(Pill(fill: ink.button, ink: ink.text))
                }
            }
            Button(intent: StopListeningIntent()) { Label("widget-stop", systemImage: "stop.fill") }
                .buttonStyle(Pill(fill: ink.stopFill, ink: ink.recording))
        }
        .fixedSize()
    }
}

/// The Lock Screen and Notification Center card: the mark and the meeting's name on top; the latest line; then
/// listening or paused with the time, and the buttons on the right.
struct ListeningView: View {
    let state: ListeningAttributes.ContentState
    /// The app has not updated it for minutes: killed, most likely, and no longer listening.
    let stale: Bool
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let ink = Palette(scheme)
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                Mark()
                Title(state: state)
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(ink.text)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 0)
            }
            if !state.line.isEmpty {
                line(ink)
                    .font(.system(size: 14))
                    .foregroundStyle(ink.muted)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            HStack(alignment: .center, spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Status(state: state, stale: stale, ink: ink)
                    if state.boardWaits == true && !stale {
                        Text("widget-board-waits")
                            .font(.system(size: 12))
                            .foregroundStyle(ink.muted)
                            .lineLimit(1)
                    }
                }
                .layoutPriority(1)
                Spacer(minLength: 8)
                Controls(state: state, stale: stale, ink: ink)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .activityBackgroundTint(ink.paper)
        .activitySystemActionForegroundColor(ink.text)
    }

    private func line(_ ink: Palette) -> Text {
        state.speaker.isEmpty ? Text(state.line) : Text(state.speaker).bold().foregroundColor(ink.text) + Text(" · ") + Text(state.line)
    }
}

/// The card's buttons: a soft rounded fill, the icon and the words in its ink.
struct Pill: ButtonStyle {
    let fill: Color
    let ink: Color

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .labelStyle(.titleAndIcon)
            .font(.system(size: 14, weight: .semibold))
            .lineLimit(1)
            .foregroundStyle(ink)
            .padding(.vertical, 8)
            .padding(.horizontal, 14)
            .background(Capsule(style: .continuous).fill(fill))
            .opacity(configuration.isPressed ? 0.6 : 1)
    }
}

/// The Dynamic Island's dot: red while listening, grey when not.
struct Dot: View {
    let running: Bool
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let ink = Palette(scheme)
        Circle().fill(running ? ink.recording : ink.quiet).frame(width: 8, height: 8)
    }
}

struct ListeningLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: ListeningAttributes.self) { context in
            ListeningView(state: context.state, stale: context.isStale)
        } dynamicIsland: { context in
            // The iPad has no Dynamic Island; ActivityKit asks for one all the same. Its background is always black,
            // so it is drawn in the dark palette.
            let running = !context.state.paused && !context.isStale
            let ink = Palette(.dark)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    Mark(size: 28).padding(.leading, 4)
                }
                DynamicIslandExpandedRegion(.center) {
                    Title(state: context.state)
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(ink.text)
                        .lineLimit(1)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Elapsed(state: context.state, running: running, width: 64)
                        .foregroundStyle(ink.muted)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    HStack(spacing: 10) {
                        Status(state: context.state, stale: context.isStale, ink: ink)
                        Spacer(minLength: 8)
                        Controls(state: context.state, stale: context.isStale, ink: ink)
                    }
                    .padding(.top, 4)
                }
            } compactLeading: {
                Dot(running: running).padding(.leading, 2)
            } compactTrailing: {
                Elapsed(state: context.state, running: running, width: 44)
                    .foregroundStyle(ink.muted)
            } minimal: {
                Dot(running: running)
            }
            .keylineTint(ink.recording)
        }
    }
}

/// Control Center's switch: on starts listening (bringing Alcyo to the front), off stops it.
@available(iOS 18.0, *)
struct ListenControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: Listening.controlKind, provider: Provider()) { on in
            ControlWidgetToggle("Alcyo", isOn: on, action: ListenToggleIntent()) { isOn in
                Label(isOn ? LocalizedStringKey("widget-listening") : LocalizedStringKey("widget-start"), systemImage: isOn ? "mic.fill" : "mic")
            }
            .tint(Palette(.light).recording)
        }
        .displayName("widget-control-name")
        .description("widget-control-about")
    }

    struct Provider: ControlValueProvider {
        var previewValue: Bool { false }

        func currentValue() async throws -> Bool {
            Listening.isOn
        }
    }
}
