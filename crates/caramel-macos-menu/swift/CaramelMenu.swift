// Caramel menu bar menu for macOS (Kite page « MAC — style macOS 27 », frames 27.1 to 27.9).
//
// A real NSMenu: frame, glass, corners, shadow, highlight, keyboard and submenus all come
// from macOS. Only three parts are drawn here, as SwiftUI views hosted in NSMenuItem.view:
// the header (logo + « Live ● » pill), the addresses (with a copy button) and Now Playing.
//
// Rust owns every piece of logic. It sends the same JSON state as the Windows web panel
// (`PanelState` in tray_panel.rs) with `caramel_menu_update`, and receives the same JSON
// actions (`PanelAction`) through the handler given to `caramel_menu_init`.

import AppKit
import SwiftUI

// MARK: - State sent by Rust (mirror of tray_panel.rs, only the fields used here)

struct Phase: Decodable, Equatable {
    var kind: String
    var library: String?
    var index: Int?
    var total: Int?
    var reason: String?
}

struct NowPlaying: Decodable, Equatable, Identifiable {
    var user: String
    /// Avatar fill of this account, `#RRGGBB` (CAR-206).
    var color: String
    var title: String
    var subtitle: String
    var percent: Int
    var id: String { user + "\u{1F}" + title + "\u{1F}" + subtitle }
}

struct Library: Decodable, Equatable {
    var id: String
    var name: String
}

struct MissingFolder: Decodable, Equatable {
    var library: String
    var path: String
}

/// A newer Caramel (Rust `UpdateView`).
struct UpdateInfo: Decodable, Equatable {
    var stage: String      // available, preparing, downloading, verifying, installing, restarting, failed
    var version: String
    var percent: Int
    var done_bytes: Int64?
    var total_bytes: Int64?
    var can_install: Bool
    var message: String?

    var busy: Bool { stage != "available" && stage != "failed" }
    /// « Cancel » still stops it: nothing on disk has changed yet.
    var cancellable: Bool { stage == "preparing" || stage == "downloading" }
    /// 0…1 for the one bar: the received bytes, full once the download is done.
    var fraction: Double {
        switch stage {
        case "preparing": return 0
        case "downloading": return Double(min(max(percent, 0), 100)) / 100
        default: return 1
        }
    }
    /// « beta.7 » for « 0.1.0-beta.7 », the whole version for a stable.
    var shortName: String {
        if let dash = version.firstIndex(of: "-") { return String(version[version.index(after: dash)...]) }
        return version
    }
}

struct MenuState: Decodable, Equatable {
    var phase: Phase
    var version: String
    var media_count: Int
    var local_url: String?
    var port: Int
    var offline: Bool
    var first_run: Bool
    var users: Int
    var autostart: Bool
    var now_playing: [NowPlaying]
    var libraries: [Library]
    var missing_folders: [MissingFolder]
    var update: UpdateInfo?
    var update_note: String?

    static let empty = MenuState(
        phase: Phase(kind: "starting"), version: "", media_count: 0, local_url: nil, port: 0,
        offline: false, first_run: false, users: 0, autostart: false, now_playing: [],
        libraries: [], missing_folders: [], update: nil, update_note: nil)
}

/// Shared by the hosted views, so an open menu follows the 5-second refresh live.
final class Model: ObservableObject {
    @Published var state = MenuState.empty
    /// Identifier of the card line the keyboard highlights (arrow keys), if any: the card
    /// draws a focus ring then, as AppKit draws nothing over a line that has its own view.
    @Published var highlighted: String? = nil
}

/// Menu line identifiers of the cards that answer the keyboard (CAR-253).
enum CardID {
    static let update = "caramel.card.update"
    static let folders = "caramel.card.folders"
}

/// The focus ring of a card the keyboard reached: Return then does what the ring's
/// caption says (Cancel, Update, Retry…).
struct KeyboardRing<Content: View>: View {
    @ObservedObject var model: Model
    let id: String
    let content: Content

    var body: some View {
        content.overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.accentColor, lineWidth: 2)
                .padding(.leading, leading - 9).padding(.trailing, trailing - 9).padding(.vertical, 1)
                .opacity(model.highlighted == id ? 1 : 0)
                .allowsHitTesting(false))
    }
}

// MARK: - Colours and fonts (Kite variables, SF Pro / SF Mono)

enum Palette {
    static let accent = Color(red: 0xE2 / 255, green: 0x5B / 255, blue: 0x13 / 255)
    static let accentText = Color(red: 0xF0 / 255, green: 0x85 / 255, blue: 0x4C / 255)
    static let green = Color(red: 0x5B / 255, green: 0xC8 / 255, blue: 0x83 / 255)
    static let greenText = Color(red: 0x3F / 255, green: 0xA8 / 255, blue: 0x66 / 255)
    static let red = Color(red: 0xFF / 255, green: 0x6B / 255, blue: 0x5E / 255)
    static let redText = Color(red: 0xE5 / 255, green: 0x4B / 255, blue: 0x3F / 255)
    /// Warnings (offline): amber, so the brand orange never reads as a problem.
    static let amber = Color(red: 0xF5 / 255, green: 0xB5 / 255, blue: 0x47 / 255)
    /// Light amber on the dark menu, deep amber on the light one.
    static let amberText = Color(NSColor(name: nil) { a in
        a.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            ? NSColor(red: 0xFF / 255, green: 0xC9 / 255, blue: 0x70 / 255, alpha: 1)
            : NSColor(red: 0xB0 / 255, green: 0x74 / 255, blue: 0x10 / 255, alpha: 1)
    })
    static let secondary = Color.secondary
    /// Dark Caramel orange of the avatar palette (CAR-206), if the server sends no colour.
    static let avatarFallback = Color(red: 0xC4 / 255, green: 0x4B / 255, blue: 0x0E / 255)

    /// `#RRGGBB` → colour; `nil` for anything else.
    static func hex(_ s: String) -> Color? {
        guard s.count == 7, s.first == "#", let v = UInt32(s.dropFirst(), radix: 16) else { return nil }
        return Color(red: Double((v >> 16) & 0xFF) / 255,
                     green: Double((v >> 8) & 0xFF) / 255,
                     blue: Double(v & 0xFF) / 255)
    }
    /// Filled status pills (white text): deep enough for white to read on light glass.
    static let greenSolid = Color(red: 0x2F / 255, green: 0x9E / 255, blue: 0x5C / 255)
    static let amberSolid = Color(red: 0xC7 / 255, green: 0x86 / 255, blue: 0x0F / 255)
    static let redSolid = Color(red: 0xE0 / 255, green: 0x48 / 255, blue: 0x3C / 255)
}

/// Minimum width of the drawn rows. They stretch to the menu's width, like native lines.
let rowWidth: CGFloat = 300
/// Where macOS 27 menus start their text and end their trailing items (no check-mark
/// column: no line uses one), so drawn rows share the native left and right edges.
let leading: CGFloat = 16
let trailing: CGFloat = 15
/// Font of native menu lines.
let menuFont = Font(NSFont.menuFont(ofSize: 0) as CTFont)

/// Height of a drawn row laid out at `rowWidth`. `fittingSize` measures at the view's ideal
/// width instead (a sentence on one line), so a card whose sentence wraps in the menu was
/// taller than its row and lost its top border.
func rowHeight<V: View>(_ view: V) -> CGFloat {
    let fit = NSHostingController(rootView: view)
        .sizeThatFits(in: NSSize(width: rowWidth, height: CGFloat.greatestFiniteMagnitude))
    return ceil(fit.height)
}

extension View {
    /// Native menu edges, full menu width.
    func menuRow(vertical: CGFloat = 4) -> some View {
        self.padding(.leading, leading).padding(.trailing, trailing).padding(.vertical, vertical)
            .frame(minWidth: rowWidth, maxWidth: .infinity, alignment: .leading)
    }
}

// MARK: - Header: logo on the left, grey text + status pill on the right (Kite « version C »)

struct Pill: View {
    let text: String
    /// Deep colour of the state: the pill is filled with it, text and dot are white
    /// (Kite « Alertes », cadre F), so it reads on light and dark glass alike.
    let color: Color
    var body: some View {
        HStack(spacing: 5) {
            Text(text).font(.system(size: 11, weight: .bold)).foregroundColor(.white)
                .lineLimit(1)
            Circle().fill(Color.white).frame(width: 6, height: 6)
        }
        .padding(.leading, 9).padding(.trailing, 8).padding(.vertical, 2)
        .background(Capsule().fill(color))
        // Always one line, as wide as its words: the text beside it gives way instead.
        .fixedSize()
    }
}

struct HeaderView: View {
    @ObservedObject var model: Model
    let logo: NSImage

    var body: some View {
        let s = model.state
        let h = header(s)
        let stopped = s.phase.kind == "stopped"
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 10) {
                Image(nsImage: logo).resizable().interpolation(.high)
                    .frame(width: 92, height: 31.1)
                    .opacity(s.phase.kind == "stopped" ? 0.55 : 1)
                Spacer(minLength: 8)
                if !h.sub.isEmpty && !stopped {
                    Text(h.sub).font(.system(size: 11)).foregroundColor(Palette.secondary)
                        .lineLimit(1).truncationMode(.tail)
                }
                Pill(text: h.pill, color: h.color)
            }
            if stopped && !h.sub.isEmpty {
                // Why it stopped, in full, under the header (« Port 8096 in use »).
                Text(h.sub).font(.system(size: 11)).foregroundColor(Palette.secondary)
                    .lineLimit(2).fixedSize(horizontal: false, vertical: true)
            }
            // An update shows its one bar in its own card, never a second one here.
            if s.phase.kind == "scanning" {
                // Caramel does not know yet how many files a scan will read: indeterminate bar.
                ProgressView().progressViewStyle(LinearProgressViewStyle(tint: Palette.accent))
                    .frame(height: 4)
            }
        }
        .padding(.top, 2)
        .menuRow()
    }

    func header(_ s: MenuState) -> (pill: String, sub: String, color: Color) {
        let items = s.media_count.grouped() + (s.media_count == 1 ? " item" : " items")
        switch s.phase.kind {
        case "stopped":
            return ("Stopped", s.phase.reason ?? "", Palette.redSolid)
        case "starting":
            return ("Starting", "Opening the library", Palette.accent)
        case "scanning":
            var sub = s.phase.library ?? ""
            if let t = s.phase.total, t > 1, let i = s.phase.index { sub += " · \(i) of \(t)" }
            return ("Scanning", sub, Palette.accent)
        default:
            if let u = s.update, u.busy {
                // The card says which version and how far: the pill alone here.
                return ("Updating", "", Palette.accent)
            }
            // The amber card below says what it means: the pill alone here, never cut.
            if s.offline { return ("Offline", "", Palette.amberSolid) }
            let n = s.missing_folders.count
            if n > 0 { return (n == 1 ? "1 problem" : "\(n) problems", items, Palette.redSolid) }
            return ("Live", items, Palette.greenSolid)
        }
    }
}

extension Int {
    func grouped() -> String {
        let f = NumberFormatter()
        f.numberStyle = .decimal
        f.locale = Locale(identifier: "en_US")
        return f.string(from: NSNumber(value: self)) ?? String(self)
    }
}

// MARK: - Update card: same card as the alerts (Kite « Alertes », cadre E, 9/12)

/// Available / downloading / installing: neutral Info card. Failed: red error card.
/// One bar, inside the card; the header only shows the « Updating » pill.
struct UpdateCard: View {
    @ObservedObject var model: Model
    let onInstall: () -> Void
    let onCancel: () -> Void
    let onNotes: () -> Void
    let onLogs: () -> Void
    @Environment(\.colorScheme) var scheme

    var body: some View {
        if let u = model.state.update {
            let level: AlertLevel = u.stage == "failed" ? .error : .info
            VStack(alignment: .leading, spacing: 9) {
                AlertHeader(level: level, icon: icon(u), fallback: "arrow.down.circle", title: title(u))
                // Both middles are always laid out, one hidden: the menu sizes this row
                // once, when it opens, and the card goes from « ready » to « downloading »
                // to « installing » while it stays open.
                ZStack(alignment: .topLeading) {
                    Text(sentence(u)).font(.system(size: 11)).foregroundColor(Palette.secondary)
                        .lineSpacing(2).fixedSize(horizontal: false, vertical: true)
                        .opacity(u.busy ? 0 : 1)
                    VStack(alignment: .leading, spacing: 6) {
                        HStack(spacing: 8) {
                            Text(stage(u)).font(.system(size: 11)).foregroundColor(Palette.secondary)
                                .lineLimit(1)
                            Spacer(minLength: 0)
                            Text(amount(u)).font(.system(size: 11, design: .monospaced))
                                .foregroundColor(Palette.secondary).lineLimit(1)
                        }
                        // Drawn by SwiftUI rather than NSProgressIndicator, whose own
                        // animation does not run while a menu is open.
                        UpdateBar(fraction: u.fraction)
                    }
                    .opacity(u.busy ? 1 : 0)
                }
                HStack(spacing: 8) {
                    if u.cancellable {
                        pill("Cancel", style: .neutral, action: onCancel)
                    } else if !u.busy {
                        pill(u.stage == "failed" ? "Try Again" : (u.can_install ? "Update" : "Download"),
                             style: u.stage == "failed" ? .neutral : .accent, action: onInstall)
                    }
                    Spacer(minLength: 0)
                    if u.busy {
                        Text(u.cancellable ? "Caramel keeps running" : "Caramel restarts by itself")
                            .font(.system(size: 11)).foregroundColor(Palette.secondary).lineLimit(1)
                    } else {
                        textButton(u.stage == "failed" ? "Show Logs" : "What’s New",
                                   action: u.stage == "failed" ? onLogs : onNotes)
                    }
                }
                .frame(height: 24)
            }
            .alertChrome(level, scheme: scheme)
        } else {
            // Gone while the menu was open: keep nothing visible until it closes.
            Color.clear.frame(minWidth: rowWidth, maxWidth: .infinity, minHeight: 1, maxHeight: 1)
        }
    }

    func icon(_ u: UpdateInfo) -> String {
        switch u.stage {
        case "failed": return "exclamationmark.circle"
        case "available": return "sparkles"
        default: return "arrow.down.to.line"
        }
    }

    func title(_ u: UpdateInfo) -> String {
        switch u.stage {
        case "failed": return "Update to \(u.version) failed"
        case "available": return "Caramel \(u.version) is ready"
        default: return "Updating to \(u.version)"
        }
    }

    /// The sentence of the ready and failed cards.
    func sentence(_ u: UpdateInfo) -> String {
        if u.stage == "failed" {
            let why = u.message ?? "The update stopped."
            return why + (why.hasSuffix(".") ? "" : ".") + " Caramel keeps running."
        }
        if !u.can_install { return "Get it from the release page." }
        return model.state.now_playing.isEmpty
            ? "Caramel restarts in a few seconds. Nobody is watching."
            : "Playback stops for a few seconds."
    }

    /// Left of the bar: what is happening.
    func stage(_ u: UpdateInfo) -> String {
        switch u.stage {
        case "preparing": return "Checking the update…"
        case "downloading": return "Downloading"
        case "verifying": return "Checking the download…"
        case "installing": return "Installing…"
        case "restarting": return "Restarting Caramel…"
        default: return ""
        }
    }

    /// Right of the bar: « 18.4 of 48.2 MB » while downloading.
    func amount(_ u: UpdateInfo) -> String {
        guard u.stage == "downloading" else { return "" }
        if let done = u.done_bytes, let total = u.total_bytes, total > 0 {
            return "\(megabytes(done)) of \(megabytes(total)) MB"
        }
        return "\(u.percent)%"
    }

    enum PillStyle { case accent, neutral }

    func pill(_ title: String, style: PillStyle, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.system(size: 12, weight: .medium)).lineLimit(1).fixedSize()
                .foregroundColor(style == .accent ? .white : .primary)
                .padding(.horizontal, 12).frame(height: 24)
                .background(Capsule().fill(style == .accent
                    ? Palette.accent : Color.primary.opacity(scheme == .dark ? 0.18 : 0.1)))
                .contentShape(Capsule())
        }
        .buttonStyle(PlainButtonStyle())
    }

    func textButton(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.system(size: 12, weight: .medium)).lineLimit(1).fixedSize()
                .foregroundColor(Palette.secondary)
                .padding(.horizontal, 12).frame(height: 24)
                .contentShape(Capsule())
        }
        .buttonStyle(PlainButtonStyle())
    }
}

/// « 12.4 » for 12 400 000 bytes (decimal megabytes, like Finder).
func megabytes(_ bytes: Int64) -> String {
    String(format: "%.1f", locale: Locale(identifier: "en_US"), Double(bytes) / 1_000_000)
}

/// The update bar: a track and a fill that follows `fraction` (0…1).
struct UpdateBar: View {
    let fraction: Double

    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Capsule().fill(Color.primary.opacity(0.16))
                Capsule().fill(Palette.accent)
                    .frame(width: g.size.width * CGFloat(min(max(fraction, 0), 1)))
            }
        }
        .frame(height: 4)
        .animation(.linear(duration: 0.15), value: fraction)
    }
}

// MARK: - First launch (27.5)

struct WelcomeView: View {
    let logo: NSImage
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 12) {
                Image(nsImage: logo).resizable().interpolation(.high).frame(width: 92, height: 31.1)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Welcome! Caramel is ready.").font(.system(size: 13, weight: .semibold))
                    HStack(spacing: 5) {
                        Circle().fill(Palette.green).frame(width: 6, height: 6)
                        Text("Running on this Mac").font(.system(size: 11)).foregroundColor(Palette.secondary)
                    }
                }
            }
            VStack(alignment: .leading, spacing: 8) {
                step(1, "Create your admin account", "Stays on this Mac, no cloud sign-in")
                step(2, "Add a Movies or TV folder", "Caramel finds posters and details")
                step(3, "Invite friends and family", "Optional, you can do it later")
            }
        }
        .menuRow(vertical: 6)
    }

    func step(_ n: Int, _ title: String, _ sub: String) -> some View {
        HStack(spacing: 10) {
            Text("\(n)").font(.system(size: 11, weight: .semibold))
                .foregroundColor(n == 1 ? .white : Palette.accentText)
                .frame(width: 20, height: 20)
                .background(Circle().fill(n == 1 ? Palette.accent : Palette.accent.opacity(0.22)))
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.system(size: 13))
                Text(sub).font(.system(size: 11)).foregroundColor(Palette.secondary)
            }
        }
    }
}

// MARK: - Alerts: one card for every problem (Kite page « Alertes », 9/12)

/// How serious an alert is: its colour, and nothing else.
enum AlertLevel {
    case error, warning, info

    var color: Color {
        switch self {
        case .error: return Palette.red
        case .warning: return Palette.amber
        case .info: return Color.primary
        }
    }

    /// Border, background and icon-circle strength (Kite « Alertes »).
    var border: Double { self == .info ? 0.22 : 0.6 }
    var fill: Double { self == .info ? 0.07 : 0.13 }
    var circle: Double { self == .info ? 0.14 : 0.24 }

    /// Icon colour: light on the dark menu, deep enough to read on the light one.
    func iconColor(_ scheme: ColorScheme) -> Color {
        switch (self, scheme) {
        case (.error, .dark): return Color(red: 0xFF / 255, green: 0x8A / 255, blue: 0x80 / 255)
        case (.error, _): return Palette.redText
        case (.warning, _): return Palette.amberText
        case (.info, _): return Color.primary
        }
    }
}

/// Round icon + short title, first line of every alert card.
struct AlertHeader: View {
    let level: AlertLevel
    let icon: String
    var fallback = "exclamationmark.triangle"
    let title: String
    @Environment(\.colorScheme) var scheme

    var body: some View {
        HStack(spacing: 8) {
            // Symbol drawn as text (not a resized image): SwiftUI centres it optically
            // in the circle, whatever its width.
            Image(systemName: symbolName(icon, or: fallback))
                .font(.system(size: 11, weight: .semibold))
                .foregroundColor(level.iconColor(scheme))
                .frame(width: 22, height: 22)
                .background(Circle().fill(level.color.opacity(level.circle)))
            Text(title).font(.system(size: 13, weight: .semibold)).lineLimit(1)
        }
    }
}

extension View {
    /// The alert frame: tinted background, 1 px border, corners 10, same edges on both
    /// sides of the menu.
    func alertChrome(_ level: AlertLevel, scheme: ColorScheme) -> some View {
        self.padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(level.color.opacity(level.fill)))
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(level.color.opacity(level.border), lineWidth: 1))
            .padding(.leading, leading - 7).padding(.trailing, trailing - 7).padding(.vertical, 3)
            .frame(minWidth: rowWidth, maxWidth: .infinity, alignment: .leading)
    }
}

/// A button drawn in an alert card: its words and what it does.
struct AlertButton {
    let title: String
    let run: () -> Void
}

/// A framed card, everything on the left: a round icon and a short title, the subjects
/// (a library name over its path) in a dark block, one sentence, then at most two
/// buttons, the main one on the left and the other on the right.
struct AlertCard: View {
    let level: AlertLevel
    let icon: String
    /// Used when this macOS has no `icon` symbol.
    var fallback = "exclamationmark.triangle"
    let title: String
    var subjects: [MissingFolder] = []
    let detail: String
    var primary: AlertButton? = nil
    var secondary: AlertButton? = nil
    /// « Retry » that stays in the open menu and says how it went (takes the place of
    /// `secondary`).
    var retry: RetryButton? = nil
    @Environment(\.colorScheme) var scheme

    var body: some View {
        let dark = scheme == .dark
        VStack(alignment: .leading, spacing: 9) {
            AlertHeader(level: level, icon: icon, fallback: fallback, title: title)
            if !subjects.isEmpty {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(subjects.enumerated()), id: \.offset) { i, m in
                        if i > 0 { Divider().opacity(0.5) }
                        VStack(alignment: .leading, spacing: 1) {
                            Text(m.library).font(.system(size: 12, weight: .semibold)).lineLimit(1)
                            Text(m.path).font(.system(size: 11, design: .monospaced))
                                .foregroundColor(Palette.secondary)
                                .lineLimit(1).truncationMode(.middle)
                        }
                        .padding(.vertical, 6)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                .padding(.horizontal, 10).padding(.vertical, 2)
                .background(RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(Color.black.opacity(dark ? 0.22 : 0.06)))
            }
            Text(detail).font(.system(size: 11)).foregroundColor(Palette.secondary)
                .lineSpacing(2).fixedSize(horizontal: false, vertical: true)
            if primary != nil || secondary != nil || retry != nil {
                HStack(spacing: 8) {
                    if let p = primary { button(p, main: true) }
                    Spacer(minLength: 0)
                    if let r = retry { r } else if let s = secondary { button(s, main: false) }
                }
                .frame(height: 24)
            }
        }
        .alertChrome(level, scheme: scheme)
    }

    func button(_ b: AlertButton, main: Bool) -> some View {
        Button(action: b.run) {
            Text(b.title).font(.system(size: 12, weight: .medium)).lineLimit(1).fixedSize()
                .foregroundColor(main ? .primary : Palette.secondary)
                .padding(.horizontal, 12).frame(height: 24)
                .background(Capsule().fill(main ? Color.primary.opacity(scheme == .dark ? 0.18 : 0.1) : Color.clear))
                .contentShape(Capsule())
        }
        .buttonStyle(PlainButtonStyle())
    }
}

/// « Retry » of the missing-folder card. The menu stays open: a small spinner while Caramel
/// looks for the folders again, then « Still not found » if one is still missing. When they
/// are all back, the menu redraws itself without the card.
struct RetryButton: View {
    @ObservedObject var model: Model
    let onRetry: () -> Void

    enum Phase { case idle, checking, stillMissing }
    @State private var phase: Phase

    init(model: Model, phase: Phase = .idle, onRetry: @escaping () -> Void) {
        self.model = model
        self.onRetry = onRetry
        _phase = State(initialValue: phase)
    }
    @Environment(\.colorScheme) var scheme

    var body: some View {
        switch phase {
        case .idle:
            Button(action: retry) {
                Text("Retry").font(.system(size: 12, weight: .medium)).lineLimit(1).fixedSize()
                    .foregroundColor(Palette.secondary)
                    .padding(.horizontal, 12).frame(height: 24)
                    .contentShape(Capsule())
            }
            .buttonStyle(PlainButtonStyle())
        case .checking:
            HStack(spacing: 6) {
                MenuSpinner()
                Text("Checking…").font(.system(size: 12)).foregroundColor(Palette.secondary)
            }
            .fixedSize().padding(.horizontal, 12).frame(height: 24)
        case .stillMissing:
            Text("Still not found").font(.system(size: 12, weight: .medium))
                .foregroundColor(AlertLevel.error.iconColor(scheme))
                .fixedSize().padding(.horizontal, 12).frame(height: 24)
        }
    }

    func retry() {
        phase = .checking
        onRetry()
        // The check takes a few milliseconds: the spinner stays long enough to be seen.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) {
            guard !model.state.missing_folders.isEmpty else { phase = .idle; return }
            phase = .stillMissing
            DispatchQueue.main.asyncAfter(deadline: .now() + 2.5) {
                if phase == .stillMissing { phase = .idle }
            }
        }
    }
}

/// A small spinning arc. Turned by a timer in the common run loop modes: neither
/// `ProgressView` nor SwiftUI animations move while a menu is tracking the mouse.
struct MenuSpinner: View {
    @State private var angle = 0.0
    @State private var timer: Timer?

    var body: some View {
        Circle().trim(from: 0.15, to: 0.85)
            .stroke(Palette.secondary, style: StrokeStyle(lineWidth: 1.6, lineCap: .round))
            .frame(width: 11, height: 11)
            .rotationEffect(.degrees(angle))
            .onAppear {
                let t = Timer(timeInterval: 1.0 / 30, repeats: true) { _ in angle += 12 }
                RunLoop.main.add(t, forMode: .common)
                timer = t
            }
            .onDisappear { timer?.invalidate() }
    }
}

// MARK: - Addresses (label + SF Mono URL + copy button)

struct AddressView: View {
    let label: String
    let url: String
    let canCopy: Bool
    @State private var copied = false

    var body: some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 1) {
                Text(label).font(.system(size: 11)).foregroundColor(Palette.secondary)
                Text(url).font(.system(size: 12, design: .monospaced)).lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 0)
            if canCopy {
                Button(action: copy) {
                    Image(nsImage: symbol(copied ? "checkmark" : "doc.on.doc"))
                        .renderingMode(.template)
                        .foregroundColor(copied ? Palette.green : Palette.secondary)
                        .frame(height: 22)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PlainButtonStyle())
                .help("Copy")
            }
        }
        .menuRow(vertical: 3)
    }

    func copy() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(url, forType: .string)
        copied = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { copied = false }
    }
}

/// Nom du symbole SF disponible sur ce macOS : `name`, sinon `fallback`.
func symbolName(_ name: String, or fallback: String?) -> String {
    if NSImage(systemSymbolName: name, accessibilityDescription: nil) != nil { return name }
    return fallback ?? name
}

func symbol(_ name: String, or fallback: String? = nil) -> NSImage {
    NSImage(systemSymbolName: name, accessibilityDescription: nil)
        ?? fallback.flatMap { NSImage(systemSymbolName: $0, accessibilityDescription: nil) }
        ?? NSImage()
}

// MARK: - Now Playing: avatar, « User · Title · S1 E4 », progress bar

struct PlayingView: View {
    @ObservedObject var model: Model
    let id: String

    var body: some View {
        if let p = model.state.now_playing.first(where: { $0.id == id }) {
            HStack(spacing: 10) {
                Text(String((p.user.trimmingCharacters(in: .whitespaces).first ?? "?")).uppercased())
                    .font(.system(size: 13, weight: .bold)).foregroundColor(.white)
                    .frame(width: 28, height: 28)
                    // One solid colour per account, white initial (CAR-206, Kite « Avatar »).
                    .background(Circle().fill(Palette.hex(p.color) ?? Palette.avatarFallback))
                VStack(alignment: .leading, spacing: 5) {
                    Text([p.user, p.title, p.subtitle].filter { !$0.isEmpty }.joined(separator: " · "))
                        .font(.system(size: 13)).lineLimit(1).truncationMode(.tail)
                    GeometryReader { g in
                        ZStack(alignment: .leading) {
                            Capsule().fill(Color.primary.opacity(0.16))
                            Capsule().fill(Palette.accent)
                                .frame(width: g.size.width * CGFloat(min(max(p.percent, 0), 100)) / 100)
                        }
                    }
                    .frame(height: 3)
                }
            }
            .menuRow()
        } else {
            // Finished while the menu was open: keep the row's height until the menu closes.
            Color.clear.frame(minWidth: rowWidth, maxWidth: .infinity, minHeight: 38, maxHeight: 38)
        }
    }
}

// MARK: - Launch at Login: label + switch, like the Wi-Fi menu (no check-mark column)

struct SwitchRow: View {
    @ObservedObject var model: Model
    let title: String
    let note: String?
    let onToggle: () -> Void

    var body: some View {
        // The switch sits on top of the row, so its size never moves the title off the
        // menu's text edge.
        HStack(spacing: 8) {
            Text(title).font(menuFont)
            Spacer(minLength: 8)
            if let note = note {
                Text(note).font(menuFont).foregroundColor(Palette.secondary).padding(.trailing, 40)
            }
        }
        .frame(minHeight: 20)
        .overlay(
            MenuSwitch(isOn: model.state.autostart, action: onToggle).fixedSize()
                // SwiftUI imposes its own control size on hosted AppKit controls.
                .controlSize(.mini)
                .accessibilityLabel(Text(title)),
            alignment: .trailing)
        .menuRow(vertical: 2)
    }
}

/// The system switch (NSSwitch), smallest size.
/// A control in a menu draws as in an inactive window (grey when on) unless the app is
/// active, so `show()` activates Caramel while the menu is open, then gives the focus back.
struct MenuSwitch: NSViewRepresentable {
    let isOn: Bool
    let action: () -> Void

    final class Coordinator: NSObject {
        var action: () -> Void
        var isOn: Bool
        init(action: @escaping () -> Void, isOn: Bool) { self.action = action; self.isOn = isOn }
        @objc func toggled(_ sender: NSSwitch) {
            action()
            // The switch flips itself on click. Show the state Rust confirms instead: if
            // the LaunchAgent could not be written, the state does not change, and the
            // switch must not stay on.
            sender.state = isOn ? .on : .off
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(action: action, isOn: isOn) }

    func makeNSView(context: Context) -> NSSwitch {
        let s = NSSwitch()
        s.controlSize = .mini
        s.target = context.coordinator
        s.action = #selector(Coordinator.toggled(_:))
        s.state = isOn ? .on : .off
        return s
    }

    func updateNSView(_ s: NSSwitch, context: Context) {
        context.coordinator.action = action
        context.coordinator.isOn = isOn
        s.state = isOn ? .on : .off
    }
}

// MARK: - Menu

public typealias Handler = @convention(c) (UnsafePointer<CChar>) -> Void

final class CaramelMenu: NSObject, NSMenuDelegate {
    let menu = NSMenu()
    let model = Model()
    let logo: NSImage
    let handler: Handler?
    var statusItem: NSStatusItem?
    var spinFrames: [NSImage] = []
    var spinTimer: Timer?
    var spinIndex = 0
    var spinInterval: TimeInterval = 0.125

    /// Loading ring: swap cached images on a timer of the main run loop. Nothing is decoded
    /// per frame; the cost left is AppKit's snapshot of the status item for the menu bar.
    func spin(_ on: Bool) {
        guard on else {
            spinTimer?.invalidate()
            spinTimer = nil
            return
        }
        guard spinTimer == nil, !spinFrames.isEmpty, let button = statusItem?.button else { return }
        spinIndex = 0
        button.image = spinFrames[0]
        let timer = Timer(timeInterval: spinInterval, repeats: true) { [weak self] _ in
            guard let self, let button = self.statusItem?.button else { return }
            self.spinIndex = (self.spinIndex + 1) % self.spinFrames.count
            button.image = self.spinFrames[self.spinIndex]
        }
        timer.tolerance = spinInterval / 5
        RunLoop.main.add(timer, forMode: .common)
        spinTimer = timer
    }

    init(logo: NSImage, handler: Handler?) {
        self.logo = logo
        self.handler = handler
        super.init()
        menu.delegate = self
        menu.autoenablesItems = false
    }

    func send(_ action: [String: String]) {
        guard let data = try? JSONSerialization.data(withJSONObject: action),
              let json = String(data: data, encoding: .utf8) else { return }
        json.withCString { handler?($0) }
    }

    /// A button drawn inside the menu: close the menu like a native line, then act.
    func run(_ action: [String: String]) {
        menu.cancelTracking()
        send(action)
    }

    @objc func menuAction(_ sender: NSMenuItem) {
        guard let action = sender.representedObject as? [String: String] else { return }
        send(action)
    }

    // Native menus open on mouse down and under the icon: same trick as tray-icon.
    func show() {
        guard let item = statusItem, let button = item.button else { return }
        previousApp = NSWorkspace.shared.frontmostApplication
        NSApp.activate(ignoringOtherApps: true)
        item.menu = menu
        button.performClick(nil)
        item.menu = nil
        button.highlight(false)
    }

    var previousApp: NSRunningApplication?

    func menuNeedsUpdate(_ menu: NSMenu) { rebuild() }

    /// True while the menu is on screen.
    var isOpen = false

    func menuWillOpen(_ menu: NSMenu) { isOpen = true }

    /// Arrow keys (or the pointer) moved over a line: a card the keyboard can use shows
    /// its focus ring.
    func menu(_ menu: NSMenu, willHighlight item: NSMenuItem?) {
        let id = item?.identifier?.rawValue
        model.highlighted = (id == CardID.update || id == CardID.folders) ? id : nil
    }

    /// Return on a highlighted card (CAR-253). A card is drawn by SwiftUI, and AppKit does
    /// not hand the keyboard to the views of menu lines: its buttons cannot be reached with
    /// Tab. So the line itself carries the action of the card's main button for the
    /// keyboard: Cancel while an update downloads, Update / Download / Try Again before it,
    /// Retry on the missing-folder card (Locate Folder… is the native Settings… line).
    /// A click on the card goes to its view, never here.
    @objc func cardAction(_ sender: NSMenuItem) {
        let s = model.state
        switch sender.identifier?.rawValue {
        case CardID.update:
            guard let u = s.update else { return }
            if u.cancellable {
                send(["action": "cancel_update"])
            } else if !u.busy {
                send(["action": "install_update"])
            }
        case CardID.folders:
            send(["action": "refresh"])
        default:
            break
        }
    }

    /// The line of a card that answers Return when highlighted.
    func keyboardCard<V: View>(_ id: String, _ view: V) -> NSMenuItem {
        let item = hosted(KeyboardRing(model: model, id: id, content: view))
        item.identifier = NSUserInterfaceItemIdentifier(id)
        item.target = self
        item.action = #selector(cardAction(_:))
        return item
    }

    func menuDidClose(_ menu: NSMenu) {
        isOpen = false
        model.highlighted = nil
        if let app = previousApp, app != NSRunningApplication.current { app.activate(options: []) }
        previousApp = nil
    }

    // MARK: Items

    func hosted<V: View>(_ view: V) -> NSMenuItem {
        let item = NSMenuItem()
        let host = NSHostingView(rootView: view)
        host.frame = NSRect(x: 0, y: 0, width: rowWidth, height: rowHeight(view))
        host.autoresizingMask = [.width]
        item.view = host
        return item
    }

    func action(_ title: String, _ act: [String: String]?, key: String = "", right: String? = nil,
                enabled: Bool = true) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: act == nil ? nil : #selector(menuAction(_:)), keyEquivalent: key)
        item.target = self
        item.representedObject = act
        item.isEnabled = enabled && act != nil
        if let right = right, !right.isEmpty {
            // « Check for Updates…   0.4.0 »: native trailing text, on the right edge.
            if #available(macOS 14.0, *) {
                item.badge = NSMenuItemBadge(string: right)
            } else {
                item.title = "\(title)  ·  \(right)"
            }
        }
        return item
    }

    func section(_ title: String) -> NSMenuItem {
        if #available(macOS 14.0, *) { return NSMenuItem.sectionHeader(title: title) }
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        item.attributedTitle = NSAttributedString(string: title, attributes: [
            .font: NSFont.boldSystemFont(ofSize: 13), .foregroundColor: NSColor.secondaryLabelColor,
        ])
        item.isEnabled = false
        return item
    }

    func rebuild() {
        let s = model.state
        let kind = s.phase.kind
        menu.removeAllItems()
        var items: [NSMenuItem] = []
        let sep = { items.append(.separator()) }
        let open = ["action": "open_ui"]
        let settings = ["action": "open_path", "path": "/settings"]
        let login = hosted(SwitchRow(
            model: model, title: "Launch at Login",
            note: s.first_run && kind != "stopped" && kind != "starting" ? "Recommended" : nil,
            onToggle: { [weak self] in self?.send(["action": "toggle_autostart"]) }))
        let quit = action("Quit Caramel", ["action": "quit"], key: "q")

        if kind == "stopped" || kind == "starting" {
            items.append(hosted(HeaderView(model: model, logo: logo)))
            if kind == "stopped" { items.append(action("Start Server", ["action": "restart"])) }
            sep()
            items.append(action("Open Caramel", open, key: "o", enabled: false))
            items.append(action("Scan Libraries", nil))
            sep()
            items.append(action("Show Logs", ["action": "show_logs"], right: kind == "stopped" ? "See why" : nil))
            // Settings is a page of the web UI: nothing answers while the server is down.
            items.append(action("Settings…", settings, key: ",", enabled: false))
            sep()
            items += [login, quit]
        } else if s.first_run {
            items.append(hosted(WelcomeView(logo: logo)))
            items.append(action("Continue Setup in Browser", open))
            sep()
            items += [login, quit]
        } else {
            let scanning = kind == "scanning"
            let healthy = !s.offline && s.missing_folders.isEmpty
            let updating = s.update?.busy ?? false
            items.append(hosted(HeaderView(model: model, logo: logo)))
            // The card carries the only update bar: kept while it runs, also when the
            // menu is opened again in the middle of it.
            if s.update != nil && (updating || !s.offline) {
                items.append(keyboardCard(CardID.update, UpdateCard(
                    model: model,
                    onInstall: { [weak self] in self?.send(["action": "install_update"]) },
                    onCancel: { [weak self] in self?.send(["action": "cancel_update"]) },
                    onNotes: { [weak self] in self?.run(["action": "update_notes"]) },
                    onLogs: { [weak self] in self?.run(["action": "show_logs"]) })))
            }

            if s.offline {
                items.append(hosted(AlertCard(
                    level: .warning, icon: "wifi.slash", title: "Friends can’t reach Caramel",
                    detail: "No internet connection. You can still watch on this Mac. Caramel reconnects by itself.")))
            }
            if !s.missing_folders.isEmpty {
                // One card for every missing folder: same problem, same fix.
                let n = s.missing_folders.count
                items.append(keyboardCard(CardID.folders, AlertCard(
                    level: .error, icon: "externaldrive.badge.xmark", fallback: "externaldrive",
                    title: n == 1 ? "Folder not found" : "\(n) folders not found",
                    subjects: s.missing_folders,
                    detail: "Plug the drive back in. Your titles stay in Caramel meanwhile.",
                    primary: AlertButton(title: "Locate Folder…") { [weak self] in self?.run(settings) },
                    retry: RetryButton(model: model) { [weak self] in self?.send(["action": "refresh"]) })))
            }

            sep()
            if s.offline {
                items.append(hosted(AddressView(label: "On This Mac", url: "http://localhost:\(s.port)", canCopy: false)))
            } else if let url = s.local_url {
                items.append(hosted(AddressView(label: "On This Network", url: url, canCopy: true)))
            }

            if healthy && !updating {
                sep()
                if s.now_playing.isEmpty {
                    items.append(section("Nobody is watching"))
                } else {
                    items.append(section("Now Playing"))
                    for p in s.now_playing { items.append(hosted(PlayingView(model: model, id: p.id))) }
                }
            }

            sep()
            items.append(action("Open Caramel", open, key: "o"))
            let scan = action("Scan Libraries", ["action": "scan_all"], enabled: !scanning && !s.libraries.isEmpty)
            if scan.isEnabled {
                let sub = NSMenu()
                sub.autoenablesItems = false
                sub.addItem(action("Scan All", ["action": "scan_all"], key: "r"))
                sub.addItem(.separator())
                for l in s.libraries { sub.addItem(action(l.name, ["action": "scan_library", "id": l.id])) }
                scan.action = nil
                scan.submenu = sub
            }
            items.append(scan)
            sep()
            items.append(action("Show Logs", ["action": "show_logs"]))
            if let u = s.update, updating {
                // 27.9
                items.append(action("What’s New in \(u.shortName)", ["action": "update_notes"]))
            } else if !s.offline {
                // Checking needs the internet, nothing else: a missing folder keeps it.
                let note = s.update_note
                items.append(action("Check for Updates…", ["action": "check_updates"], right: note ?? s.version,
                                    enabled: note != "Checking…"))
            }
            items.append(action("Settings…", settings, key: ","))
            sep()
            items.append(login)
            if healthy { items.append(action("Restart Server", ["action": "restart"])) }
            items.append(quit)
        }
        items.forEach(menu.addItem)
    }
}

// MARK: - C entry points called from Rust (tray_macos.rs). Main thread only.

private var shared: CaramelMenu?

/// `status_item`: the NSStatusItem created by tray-icon (unretained pointer).
/// `logo`: PNG bytes of the CARAMEL logo. `handler`: receives PanelAction JSON.
@_cdecl("caramel_menu_init")
public func caramel_menu_init(_ statusItem: UnsafeMutableRawPointer, _ logo: UnsafePointer<UInt8>,
                              _ logoLen: Int, _ handler: Handler?) {
    let data = Data(bytes: logo, count: logoLen)
    let image = NSImage(data: data) ?? NSImage()
    image.size = NSSize(width: 120, height: 41)
    let menu = CaramelMenu(logo: image, handler: handler)
    menu.statusItem = Unmanaged<NSStatusItem>.fromOpaque(statusItem).takeUnretainedValue()
    shared = menu
}

/// New PanelState JSON. An open menu updates its drawn rows at once; the native lines are
/// rebuilt the next time it opens, except when someone starts or stops watching: the
/// « Nobody is watching » line is native, so the open menu is rebuilt then, or a play that
/// starts while the menu is open would only show up after closing and reopening it.
@_cdecl("caramel_menu_update")
public func caramel_menu_update(_ json: UnsafePointer<CChar>) {
    guard let menu = shared,
          let state = try? JSONDecoder().decode(MenuState.self, from: Data(String(cString: json).utf8)),
          state != menu.model.state else { return }
    let watchersChanged = state.now_playing.map(\.id) != menu.model.state.now_playing.map(\.id)
    // A folder found again (« Retry ») takes its card away, and brings back the lines
    // that only show when all is well.
    let foldersChanged = state.missing_folders != menu.model.state.missing_folders
    menu.model.state = state
    if menu.isOpen && (watchersChanged || foldersChanged) { menu.rebuild() }
}

/// Open the menu under the icon (on the next turn of the run loop, after the click's own
/// mouse-down handling has finished).
@_cdecl("caramel_menu_show")
public func caramel_menu_show() {
    DispatchQueue.main.async { shared?.show() }
}

/// Frames of the menu bar's loading ring: `count` RGBA images of `frameLen` bytes,
/// `width` × `height` pixels, made into template images once, shown one every `interval` s.
@_cdecl("caramel_menu_set_spinner")
public func caramel_menu_set_spinner(_ rgba: UnsafePointer<UInt8>, _ frameLen: Int, _ count: Int,
                                     _ width: UInt32, _ height: UInt32, _ interval: Double) {
    guard let menu = shared else { return }
    menu.spinInterval = interval
    let w = Int(width), h = Int(height)
    // Same size as tray-icon gives its icons: at most 22 points high, aspect kept.
    let scale = max(1, CGFloat(h) / 22)
    menu.spinFrames = (0..<count).compactMap { i in
        guard let rep = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h, bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
            bitmapFormat: .alphaNonpremultiplied, bytesPerRow: w * 4, bitsPerPixel: 32),
            let data = rep.bitmapData else { return nil }
        data.update(from: rgba + i * frameLen, count: frameLen)
        let image = NSImage(size: NSSize(width: CGFloat(w) / scale, height: CGFloat(h) / scale))
        image.addRepresentation(rep)
        image.isTemplate = true
        return image
    }
}

/// Start or stop the loading ring. Stopping leaves the image as it is: Rust sets the next one.
@_cdecl("caramel_menu_spin")
public func caramel_menu_spin(_ on: Bool) {
    shared?.spin(on)
}
