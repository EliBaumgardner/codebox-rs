// Drives the Gemini desktop app through the Accessibility API, so a nudge reaches the chat that
// belongs to the codebox-rig conversation even when Gemini sits on another desktop, behind a
// floating terminal panel, in full screen, or with its window closed.
//
//   bridge-nudge-ax <bundle-id> nudge <chat-key> <state-file> <bootstrap> <text>
//       open the chat recorded for <chat-key> in <state-file>, or set up a new one (Task mode,
//       the model and folder below, <bootstrap> sent first) and record it; then send <text>
//   bridge-nudge-ax <bundle-id> check   find Gemini's window and chat input; wakes a sleeping
//                                       display and changes nothing else
//   bridge-nudge-ax <bundle-id> state   print the display, screen lock and window as they are
//   bridge-nudge-ax <bundle-id> dump    list the inputs and buttons it can see
//   bridge-nudge-ax <bundle-id> usage   read Current usage / Weekly limit % from Settings
//
// A chat is found again by its title in Gemini's Chats menu and confirmed by "chat <key>:",
// which the bootstrap and every turn prompt carry. Windows on another desktop are invisible to
// the public Accessibility API, so they are looked up through the private
// _AXUIElementCreateWithRemoteToken. CODEBOX_BRIDGE_MODEL_LABEL (default Neon) and
// CODEBOX_BRIDGE_FOLDER (default GitHub) choose the new chat's model and folder.
//
// Gemini's window leaves the Accessibility tree while the Mac's display is asleep, so a nudge that
// finds no window wakes the display first and waits for the window to come back, and holds the
// display awake until it has sent its message. A locked screen or a display that will not wake
// (a closed lid) is reported as such, with its own exit code.
//
// Gemini hands a local MCP server's tools to the model only for a message that @-mentions the
// server, so every message starts with an @-mention of the reply tool's server, picked from
// Gemini's @ menu (CODEBOX_BRIDGE_TOOL_HANDLE, default codebox-bridge; empty turns it off). When the
// menu has no such server the message goes without it, and Neon writes the reply file instead.
import AppKit
import ApplicationServices
import IOKit.pwr_mgt

@_silgen_name("_AXUIElementCreateWithRemoteToken")
func _AXUIElementCreateWithRemoteToken(_ token: CFData) -> Unmanaged<AXUIElement>?

let maxVisitedElements = 20000
let maxRemoteElementId: UInt64 = 4000
let remoteTokenMagic: Int32 = 0x636f636f
let composerAncestorLevels = 3
let returnKeyCode: CGKeyCode = 36
let pollSeconds = 0.1
let sendSettleSeconds = 0.4
let sendConfirmPolls = 20
let menuReadyPolls = 100
let windowOpenPolls = 80
let displayWakePolls = 150
/// A screen still locked this long after its display came on is waiting for a password.
let lockSettlePolls = 30
let fullScreenExitPolls = 40
let chatLoadPolls = 60
let setupStepPolls = 30
let bootstrapReplyPolls = 1800
let chatTitlePolls = 300
let maxModelSteps = 12
let windowTitlePrefix = "Gemini — "
let newChatTitle = "New chat"
let modelLabel = ProcessInfo.processInfo.environment["CODEBOX_BRIDGE_MODEL_LABEL"] ?? "Neon"
let folderLabel = ProcessInfo.processInfo.environment["CODEBOX_BRIDGE_FOLDER"] ?? "GitHub"
let toolHandle = ProcessInfo.processInfo.environment["CODEBOX_BRIDGE_TOOL_HANDLE"] ?? "codebox-bridge"
let mentionPolls = 20
let snapshotMaxElements = 4000
let snapshotRoles: Set<String> = ["AXButton", "AXMenu", "AXMenuItem", "AXMenuButton", "AXPopUpButton", "AXPopover", "AXSheet", "AXTextArea", "AXTextField"]

let exitAppMissing: Int32 = 3
let exitNoWindow: Int32 = 4
let exitNotSent: Int32 = 5
let exitChatMissing: Int32 = 6
let exitSetupFailed: Int32 = 7
let exitScreenLocked: Int32 = 8
let exitDisplayAsleep: Int32 = 9
let powerAssertionName = "codebox-rig bridge nudge"
let exitUsage: Int32 = 64

/// The app a failed nudge describes in its snapshot, and the file the snapshot goes to. Both are
/// set once a nudge knows its bridge folder; a failure before that leaves no snapshot.
var snapshotApp: NSRunningApplication?
var snapshotPath: String?
/// The app that was in front when Gemini's window was brought on screen, to give the front back to.
var frontToRestore: NSRunningApplication?
/// What setting up a new chat needed, for the line the nudge prints.
var chatSetupNote = ""

func fail(_ message: String, _ code: Int32) -> Never {
    var line = "bridge-nudge-ax: " + message
    if let path = writeFailureSnapshot(message, code) {
        line += " (what the nudge saw: \(path))"
    }
    giveFrontBack()
    FileHandle.standardError.write((line + "\n").data(using: .utf8)!)
    exit(code)
}

func attribute(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    AXUIElementCopyAttributeValue(element, name as CFString, &value)
    return value
}

func text(_ element: AXUIElement, _ name: String) -> String {
    return attribute(element, name) as? String ?? ""
}

func children(_ element: AXUIElement) -> [AXUIElement] {
    return attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? []
}

func press(_ element: AXUIElement) {
    AXUIElementPerformAction(element, kAXPressAction as CFString)
}

func poll(_ attempts: Int, until done: () -> Bool) -> Bool {
    for _ in 0..<attempts {
        if done() {
            return true
        }
        Thread.sleep(forTimeInterval: pollSeconds)
    }
    return done()
}

func firstElement(from roots: [AXUIElement], where matches: (AXUIElement) -> Bool) -> AXUIElement? {
    var queue = roots
    var index = 0
    while index < queue.count && index < maxVisitedElements {
        let element = queue[index]
        index += 1
        if matches(element) {
            return element
        }
        queue.append(contentsOf: children(element))
    }
    return nil
}

func isStandardWindow(_ element: AXUIElement) -> Bool {
    return text(element, kAXRoleAttribute) == "AXWindow" && text(element, kAXSubroleAttribute) == "AXStandardWindow"
}

func remoteElement(pid: pid_t, id: UInt64) -> AXUIElement? {
    var token = Data()
    withUnsafeBytes(of: pid) { token.append(contentsOf: $0) }
    withUnsafeBytes(of: Int32(0)) { token.append(contentsOf: $0) }
    withUnsafeBytes(of: remoteTokenMagic) { token.append(contentsOf: $0) }
    withUnsafeBytes(of: id) { token.append(contentsOf: $0) }
    return _AXUIElementCreateWithRemoteToken(token as CFData)?.takeRetainedValue()
}

func mainWindow(of app: NSRunningApplication, root: AXUIElement) -> AXUIElement? {
    let visible = attribute(root, kAXWindowsAttribute) as? [AXUIElement] ?? []
    if let window = visible.first(where: isStandardWindow) {
        return window
    }
    for id in 0..<maxRemoteElementId {
        if let element = remoteElement(pid: app.processIdentifier, id: id), isStandardWindow(element) {
            return element
        }
    }
    return nil
}

func menuItems(of root: AXUIElement, in menuTitle: String) -> [AXUIElement] {
    guard let menuBar = attribute(root, kAXMenuBarAttribute) else { return [] }
    let barItems = children(menuBar as! AXUIElement)
    guard let barItem = barItems.first(where: { text($0, kAXTitleAttribute) == menuTitle }) else { return [] }
    return children(barItem).flatMap(children)
}

func menuItem(of root: AXUIElement, in menuTitle: String, titled title: String) -> AXUIElement? {
    return menuItems(of: root, in: menuTitle).first { text($0, kAXTitleAttribute) == title }
}

func chatTitle(of window: AXUIElement) -> String {
    let title = text(window, kAXTitleAttribute)
    return title.hasPrefix(windowTitlePrefix) ? String(title.dropFirst(windowTitlePrefix.count)) : title
}

func chatMarker(_ key: String) -> String {
    return "chat \(key):"
}

func chatShowsKey(_ window: AXUIElement, _ key: String) -> Bool {
    let marker = chatMarker(key)
    return firstElement(from: [window]) { element in
        text(element, kAXDescriptionAttribute).contains(marker) || text(element, kAXValueAttribute).contains(marker)
    } != nil
}

func chatInput(in window: AXUIElement) -> AXUIElement? {
    return firstElement(from: [window]) { element in
        text(element, kAXRoleAttribute) == "AXTextArea"
            && text(element, kAXHelpAttribute).localizedCaseInsensitiveContains("prompt")
    }
}

func button(in window: AXUIElement, described label: String) -> AXUIElement? {
    return firstElement(from: [window]) { element in
        text(element, kAXRoleAttribute) == "AXButton" && text(element, kAXDescriptionAttribute) == label
    }
}

func isButton(_ element: AXUIElement, labelledWith words: [String]) -> Bool {
    guard text(element, kAXRoleAttribute) == "AXButton" else { return false }
    let label = text(element, kAXDescriptionAttribute) + " " + text(element, kAXHelpAttribute)
    return words.contains { label.localizedCaseInsensitiveContains($0) }
}

func composer(around input: AXUIElement) -> AXUIElement {
    var container = input
    for _ in 0..<composerAncestorLevels {
        guard let parent = attribute(container, kAXParentAttribute) else { break }
        container = parent as! AXUIElement
    }
    return container
}

func inputValue(_ input: AXUIElement) -> String {
    return text(input, kAXValueAttribute).trimmingCharacters(in: .whitespacesAndNewlines)
}

func pressReturn(pid: pid_t) {
    let source = CGEventSource(stateID: .hidSystemState)
    let down = CGEvent(keyboardEventSource: source, virtualKey: returnKeyCode, keyDown: true)
    let up = CGEvent(keyboardEventSource: source, virtualKey: returnKeyCode, keyDown: false)
    down?.postToPid(pid)
    up?.postToPid(pid)
}

func leaveFullScreen(_ window: AXUIElement) {
    guard attribute(window, "AXFullScreen") as? Bool == true else { return }
    AXUIElementSetAttributeValue(window, "AXFullScreen" as CFString, kCFBooleanFalse)
    _ = poll(fullScreenExitPolls) { attribute(window, "AXFullScreen") as? Bool != true }
}

func displayAsleep() -> Bool {
    return CGDisplayIsAsleep(CGMainDisplayID()) != 0
}

func screenLocked() -> Bool {
    let session = CGSessionCopyCurrentDictionary() as? [String: Any]
    return session?["CGSSessionScreenIsLocked"] as? Bool ?? false
}

func allElements(from roots: [AXUIElement], limit: Int, where matches: (AXUIElement) -> Bool) -> [AXUIElement] {
    var found: [AXUIElement] = []
    var queue = roots
    var index = 0
    while index < queue.count && index < limit {
        let element = queue[index]
        index += 1
        if matches(element) {
            found.append(element)
        }
        queue.append(contentsOf: children(element))
    }
    return found
}

/// One line for each control under `root` that a nudge acts on or waits for.
func describeControls(under root: AXUIElement) -> [String] {
    let controls = allElements(from: [root], limit: snapshotMaxElements) { snapshotRoles.contains(text($0, kAXRoleAttribute)) }
    return controls.compactMap { element in
        let role = text(element, kAXRoleAttribute)
        let title = text(element, kAXTitleAttribute)
        let label = text(element, kAXDescriptionAttribute)
        let help = text(element, kAXHelpAttribute)
        if role != "AXMenu" && (title + label + help).isEmpty {
            return nil
        }
        return "  \(role) title=\(title) desc=\(label) help=\(help)"
    }
}

/// Appends what a failing nudge can see of the app to `snapshotPath`: the display and lock, how
/// the window is reached, and the controls under it and under the app's other elements (the menu
/// bar left out, since it lists every chat). Returns the file's path, or nil when none was written.
func writeFailureSnapshot(_ message: String, _ code: Int32) -> String? {
    guard let app = snapshotApp, let path = snapshotPath else { return nil }
    snapshotPath = nil
    let root = AXUIElementCreateApplication(app.processIdentifier)
    let publicWindows = attribute(root, kAXWindowsAttribute) as? [AXUIElement] ?? []
    let window = mainWindow(of: app, root: root)
    let menuBar = attribute(root, kAXMenuBarAttribute)
    let turn = ProcessInfo.processInfo.environment["CODEBOX_BRIDGE_TURN_ID"] ?? "unknown"
    var route = "none"
    if let window {
        route = publicWindows.contains(where: { CFEqual($0, window) }) ? "public API" : "remote token only"
    }
    var lines = [
        "nudge for \(turn) failed with exit \(code): \(message)",
        "at \(ISO8601DateFormatter().string(from: Date()))",
        "display=\(displayAsleep() ? "asleep" : "awake") screen=\(screenLocked() ? "locked" : "unlocked") frontmost=\(NSWorkspace.shared.frontmostApplication?.localizedName ?? "?") hidden=\(app.isHidden) window on screen=\(windowOnScreen(app))",
        "windows through the public API=\(publicWindows.count) main window=\(route)",
    ]
    if let window {
        lines.append("window title=\(text(window, kAXTitleAttribute)) minimized=\(attribute(window, kAXMinimizedAttribute) as? Bool ?? false) fullscreen=\(attribute(window, "AXFullScreen") as? Bool ?? false)")
        lines.append("controls under the window:")
        lines += describeControls(under: window)
    }
    let others = children(root).filter { child in
        if let menuBar, CFEqual(child, menuBar) {
            return false
        }
        if let window, CFEqual(child, window) {
            return false
        }
        return true
    }
    lines.append("other elements of the app: \(others.count)")
    for other in others {
        lines.append(" \(text(other, kAXRoleAttribute)) subrole=\(text(other, kAXSubroleAttribute)) title=\(text(other, kAXTitleAttribute))")
        lines += describeControls(under: other)
    }
    let block = (lines.joined(separator: "\n") + "\n\n").data(using: .utf8)!
    if let handle = FileHandle(forWritingAtPath: path) {
        handle.seekToEndOfFile()
        handle.write(block)
        handle.closeFile()
        return path
    }
    return FileManager.default.createFile(atPath: path, contents: block) ? path : nil
}

/// Keeps the display from sleeping for as long as this process runs.
/// Whether a window of `app` is on the screen the person sees: not on another desktop, not behind
/// the lock screen.
func windowOnScreen(_ app: NSRunningApplication) -> Bool {
    let shown = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    return shown.contains { window in
        window[kCGWindowOwnerPID as String] as? pid_t == app.processIdentifier && window[kCGWindowLayer as String] as? Int == 0
    }
}

/// Gemini opens its pop-up menus, the Folders menu and the @ menu, only while its window is on
/// screen: with the window on another desktop the button is pressed and no menu appears. Brings
/// the window on screen when it is not, and remembers the app to give the front back to.
/// Returns whether it had to.
@discardableResult
func bringOnScreen(_ app: NSRunningApplication) -> Bool {
    if windowOnScreen(app) {
        return false
    }
    let previous = NSWorkspace.shared.frontmostApplication
    app.activate()
    _ = poll(windowOpenPolls) { windowOnScreen(app) }
    if let previous, previous.processIdentifier != app.processIdentifier {
        frontToRestore = previous
    }
    return true
}

func giveFrontBack() {
    frontToRestore?.activate()
    frontToRestore = nil
}

func holdDisplayAwake() {
    var assertion: IOPMAssertionID = 0
    IOPMAssertionCreateWithName(
        kIOPMAssertionTypePreventUserIdleDisplaySleep as CFString,
        IOPMAssertionLevel(kIOPMAssertionLevelOn),
        powerAssertionName as CFString,
        &assertion)
}

/// Gemini's window as the Accessibility tree has it now, after waking the display when the window
/// is missing because the display is asleep. Returns nil when Gemini has no window open.
///
/// The session reports itself locked from the moment the display sleeps, also inside the delay
/// before a password is required, where waking the display is all it takes. So a lock is judged
/// only after the wake: a screen still locked with the display on needs its password.
func reachableWindow(app: NSRunningApplication, root: AXUIElement) -> AXUIElement? {
    if let window = mainWindow(of: app, root: root) {
        return window
    }
    let name = app.localizedName ?? "the app"
    let lockedMessage = "the Mac's screen is locked, so \(name)'s window cannot be reached; unlock the Mac"
    guard displayAsleep() else {
        if screenLocked() {
            fail(lockedMessage, exitScreenLocked)
        }
        return nil
    }
    var activity: IOPMAssertionID = 0
    IOPMAssertionDeclareUserActivity(powerAssertionName as CFString, kIOPMUserActiveLocal, &activity)
    var window: AXUIElement?
    var lockedPolls = 0
    _ = poll(displayWakePolls) {
        window = mainWindow(of: app, root: root)
        if window != nil {
            return true
        }
        lockedPolls = !displayAsleep() && screenLocked() ? lockedPolls + 1 : 0
        return lockedPolls >= lockSettlePolls
    }
    if window == nil && displayAsleep() {
        fail("the Mac's display is asleep and did not wake (is the lid closed?), so \(name)'s window cannot be reached", exitDisplayAsleep)
    }
    if window == nil && screenLocked() {
        fail(lockedMessage, exitScreenLocked)
    }
    return window
}

func ensureWindow(app: NSRunningApplication, root: AXUIElement) -> AXUIElement {
    if let window = reachableWindow(app: app, root: root) {
        leaveFullScreen(window)
        return window
    }
    // A Gemini that was just launched has no menu bar in the Accessibility tree for a moment.
    var openAppItem: AXUIElement?
    _ = poll(menuReadyPolls) {
        openAppItem = menuItem(of: root, in: "File", titled: "Open App")
        return openAppItem != nil
    }
    guard let openApp = openAppItem else {
        fail("\(app.localizedName ?? "the app") has no window and no File > Open App menu item", exitNoWindow)
    }
    let previous = NSWorkspace.shared.frontmostApplication
    press(openApp)
    var opened: AXUIElement?
    _ = poll(windowOpenPolls) {
        opened = mainWindow(of: app, root: root)
        return opened != nil
    }
    if let previous, previous.processIdentifier != app.processIdentifier {
        previous.activate()
    }
    guard let window = opened else {
        let name = app.localizedName ?? "the app"
        if screenLocked() {
            fail("the Mac's screen is locked, so \(name)'s window cannot be reached; unlock the Mac", exitScreenLocked)
        }
        if displayAsleep() {
            fail("the Mac's display went to sleep, so \(name)'s window cannot be reached", exitDisplayAsleep)
        }
        fail("\(name)'s window did not open; open it from the Dock", exitNoWindow)
    }
    leaveFullScreen(window)
    return window
}

/// Starts the input with an @-mention of the reply tool's server, picked from the @ menu that
/// typing "@<handle>" opens, so Gemini offers the server's tools for this message. Returns false,
/// with the input emptied, when the menu has no such server.
func mentionTool(in input: AXUIElement, root: AXUIElement) -> Bool {
    if toolHandle.isEmpty {
        return false
    }
    let mention = "@" + toolHandle
    AXUIElementSetAttributeValue(input, kAXValueAttribute as CFString, mention as CFString)
    var item: AXUIElement?
    _ = poll(mentionPolls) {
        item = firstElement(from: [root]) { element in
            text(element, kAXRoleAttribute) == "AXButton" && text(element, kAXDescriptionAttribute).hasPrefix(toolHandle + ",")
        }
        return item != nil
    }
    if let item {
        press(item)
        if poll(mentionPolls, until: { inputValue(input).hasPrefix(mention) }) {
            return true
        }
    }
    AXUIElementSetAttributeValue(input, kAXValueAttribute as CFString, "" as CFString)
    return false
}

/// Sends `message`, headed by the reply tool's @-mention when Gemini has that server; returns
/// whether the mention went with it.
@discardableResult
func send(_ message: String, in window: AXUIElement, app: NSRunningApplication, root: AXUIElement) -> Bool {
    guard let input = chatInput(in: window) else {
        fail("no chat input found in \(app.localizedName ?? "the app")'s window", exitNoWindow)
    }
    AXUIElementSetAttributeValue(input, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    let mentioned = mentionTool(in: input, root: root)
    // After the mention, the text is inserted at the caret rather than replacing the input, so
    // the picked server stays attached.
    let setResult = mentioned
        ? AXUIElementSetAttributeValue(input, kAXSelectedTextAttribute as CFString, message as CFString)
        : AXUIElementSetAttributeValue(input, kAXValueAttribute as CFString, message as CFString)
    if setResult != .success {
        fail("could not set the chat input's text (AXError \(setResult.rawValue))", exitNoWindow)
    }
    Thread.sleep(forTimeInterval: sendSettleSeconds)
    if let sendButton = firstElement(from: [composer(around: input)], where: { isButton($0, labelledWith: ["Send", "Submit"]) }) {
        press(sendButton)
    } else {
        pressReturn(pid: app.processIdentifier)
    }
    if !poll(sendConfirmPolls, until: { inputValue(input).isEmpty }) {
        fail("the text is in \(app.localizedName ?? "the app")'s chat input but was not sent", exitNotSent)
    }
    return mentioned
}

struct ChatRecord {
    let key: String
    let title: String
}

func readChatRecord(_ path: String) -> ChatRecord? {
    guard let data = FileManager.default.contents(atPath: path) else { return nil }
    guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: String] else {
        fail("\(path) is not a JSON object of strings; delete it to start a new Gemini chat", exitUsage)
    }
    guard let key = object["chat_key"], let title = object["title"] else {
        fail("\(path) lacks chat_key or title; delete it to start a new Gemini chat", exitUsage)
    }
    return ChatRecord(key: key, title: title)
}

func writeChatRecord(_ record: ChatRecord, to path: String) {
    let object = ["chat_key": record.key, "title": record.title]
    let data = try! JSONSerialization.data(withJSONObject: object, options: [.prettyPrinted, .sortedKeys])
    if !FileManager.default.createFile(atPath: path, contents: data) {
        fail("could not write \(path)", exitSetupFailed)
    }
}

func returnToChat(_ record: ChatRecord, window: AXUIElement, root: AXUIElement) {
    if chatTitle(of: window) == record.title && chatShowsKey(window, record.key) {
        return
    }
    let candidates = menuItems(of: root, in: "Chats").filter { text($0, kAXTitleAttribute) == record.title }
    for candidate in candidates {
        press(candidate)
        if poll(chatLoadPolls, until: { chatTitle(of: window) == record.title && chatShowsKey(window, record.key) }) {
            return
        }
    }
    fail("this conversation's Gemini chat \"\(record.title)\" is not among the recent chats in Gemini's Chats menu; open it once in Gemini, or run /clear to start a new chat", exitChatMissing)
}

func switchToTask(root: AXUIElement) {
    guard let toTask = menuItem(of: root, in: "View", titled: "Switch to Task") else { return }
    press(toTask)
    if !poll(setupStepPolls, until: { menuItem(of: root, in: "View", titled: "Switch to Chat") != nil }) {
        fail("the new Gemini chat did not switch to Task", exitSetupFailed)
    }
}

func selectModel(window: AXUIElement, root: AXUIElement) {
    let isModelButton = { (element: AXUIElement) in
        text(element, kAXRoleAttribute) == "AXButton" && text(element, kAXDescriptionAttribute).hasSuffix("Choose model")
    }
    for _ in 0..<maxModelSteps {
        guard let model = firstElement(from: [window], where: isModelButton) else {
            fail("no model menu found in the new Gemini chat", exitSetupFailed)
        }
        if text(model, kAXDescriptionAttribute).hasPrefix(modelLabel) {
            return
        }
        guard let nextModel = menuItem(of: root, in: "Edit", titled: "Next Model") else {
            fail("Gemini has no Edit > Next Model menu item", exitSetupFailed)
        }
        press(nextModel)
        Thread.sleep(forTimeInterval: sendSettleSeconds)
    }
    fail("model \(modelLabel) not found among Gemini's models (set CODEBOX_BRIDGE_MODEL_LABEL)", exitSetupFailed)
}

func selectFolder(window: AXUIElement) {
    if button(in: window, described: folderLabel) != nil {
        return
    }
    guard let folders = button(in: window, described: "Folders") else {
        fail("no Folders button in the new Gemini chat", exitSetupFailed)
    }
    press(folders)
    var folderItem: AXUIElement?
    _ = poll(setupStepPolls) {
        folderItem = firstElement(from: [window]) { text($0, kAXRoleAttribute) == "AXMenuItem" && text($0, kAXTitleAttribute) == folderLabel }
        return folderItem != nil
    }
    guard let folderItem else {
        let items = allElements(from: [window], limit: maxVisitedElements) { text($0, kAXRoleAttribute) == "AXMenuItem" }
        let titles = items.map { text($0, kAXTitleAttribute) }.filter { !$0.isEmpty }
        let seen = titles.isEmpty ? "no menu items appeared under the window" : "the menu showed " + titles.joined(separator: ", ")
        fail("folder \(folderLabel) was not found in Gemini's Folders menu within \(setupStepPolls / 10) s: \(seen) (CODEBOX_BRIDGE_FOLDER names the folder)", exitSetupFailed)
    }
    press(folderItem)
    if !poll(setupStepPolls, until: { button(in: window, described: folderLabel) != nil }) {
        fail("the new Gemini chat did not take folder \(folderLabel)", exitSetupFailed)
    }
}

func startChat(_ key: String, bootstrap: String, window: AXUIElement, root: AXUIElement, app: NSRunningApplication) -> ChatRecord {
    guard let newChat = menuItem(of: root, in: "File", titled: "New Chat") else {
        fail("Gemini has no File > New Chat menu item", exitSetupFailed)
    }
    press(newChat)
    if !poll(setupStepPolls, until: { chatTitle(of: window) == newChatTitle && chatInput(in: window) != nil }) {
        fail("Gemini did not open a new chat", exitSetupFailed)
    }
    switchToTask(root: root)
    selectModel(window: window, root: root)
    let broughtOnScreen = bringOnScreen(app)
    chatSetupNote = broughtOnScreen
        ? " (new chat; Gemini's window was brought on screen for its menus)"
        : " (new chat; Gemini's window was on screen)"
    selectFolder(window: window)
    send("codebox-rig \(chatMarker(key))\n\n" + bootstrap, in: window, app: app, root: root)
    let answered = poll(bootstrapReplyPolls) {
        firstElement(from: [window]) { text($0, "AXIdentifier") == "copy-button" } != nil
    }
    if !answered {
        fail("Gemini did not answer the setup prompt in the new chat", exitSetupFailed)
    }
    _ = poll(chatTitlePolls) { chatTitle(of: window) != newChatTitle }
    return ChatRecord(key: key, title: chatTitle(of: window))
}

func nudge(_ arguments: [String], app: NSRunningApplication, root: AXUIElement) {
    if arguments.count < 7 {
        fail("nudge needs <chat-key> <state-file> <bootstrap> <text>", exitUsage)
    }
    let key = arguments[3]
    let stateFile = arguments[4]
    let turn = ProcessInfo.processInfo.environment["CODEBOX_BRIDGE_TURN_ID"] ?? "unknown"
    snapshotApp = app
    snapshotPath = ((stateFile as NSString).deletingLastPathComponent as NSString).appendingPathComponent("nudge-failure-\(turn).txt")
    holdDisplayAwake()
    let window = ensureWindow(app: app, root: root)
    if let record = readChatRecord(stateFile), record.key == key {
        returnToChat(record, window: window, root: root)
        // The MCP tool returns before Gemini finishes its Task. Give the previous
        // acknowledgement time to arrive before composing another message.
        if let prior = ProcessInfo.processInfo.environment["CODEBOX_BRIDGE_PREVIOUS_TURN"],
           !prior.isEmpty {
            let expected = "Done: " + prior
            _ = poll(chatLoadPolls) {
                firstElement(from: [window]) { item in
                    text(item, kAXDescriptionAttribute).contains(expected)
                        || text(item, kAXValueAttribute).contains(expected)
                } != nil
            }
        }
    } else {
        let record = startChat(key, bootstrap: arguments[5], window: window, root: root, app: app)
        writeChatRecord(record, to: stateFile)
    }
    let mentioned = send(arguments[6], in: window, app: app, root: root)
    giveFrontBack()
    print("sent to \(chatTitle(of: window))" + (mentioned ? " with @\(toolHandle)" : " without @\(toolHandle) (not in Gemini's @ menu)") + chatSetupNote)
}

func settingsWindow(of root: AXUIElement) -> AXUIElement? {
    let wins = attribute(root, kAXWindowsAttribute) as? [AXUIElement] ?? []
    return wins.first {
        let title = text($0, kAXTitleAttribute)
        return !title.hasPrefix(windowTitlePrefix) && title != newChatTitle
    }
}

func parsePercentUsed(_ value: String) -> Int? {
    let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
    guard let pctIdx = trimmed.firstIndex(of: "%") else { return nil }
    let numStr = trimmed[..<pctIdx].trimmingCharacters(in: .whitespaces)
    guard !numStr.isEmpty, let n = Int(numStr), (0...100).contains(n) else { return nil }
    let rest = trimmed[trimmed.index(after: pctIdx)...].lowercased()
    return rest.contains("used") || rest.trimmingCharacters(in: .whitespaces).isEmpty ? n : nil
}

func collectUsagePercentages(in window: AXUIElement) -> (Int?, Int?) {
    var queue = [window]
    var index = 0
    var section = ""
    var currentPct: Int?
    var weeklyPct: Int?
    var ordered: [Int] = []

    while index < queue.count && index < 6000 {
        let element = queue[index]
        index += 1
        if text(element, kAXRoleAttribute) == "AXStaticText" {
            let val = text(element, kAXValueAttribute).trimmingCharacters(in: .whitespacesAndNewlines)
            let low = val.lowercased()
            if low == "current usage" {
                section = "current"
            } else if low == "weekly limit" {
                section = "weekly"
            } else if let pct = parsePercentUsed(val) {
                ordered.append(pct)
                if section == "current" && currentPct == nil {
                    currentPct = pct
                } else if section == "weekly" && weeklyPct == nil {
                    weeklyPct = pct
                }
            }
        }
        queue.append(contentsOf: children(element))
    }
    if currentPct == nil && !ordered.isEmpty {
        currentPct = ordered[0]
    }
    if weeklyPct == nil && ordered.count >= 2 {
        weeklyPct = ordered[1]
    }
    return (currentPct, weeklyPct)
}

func readUsage(root: AXUIElement) {
    var openedByUs = false
    if settingsWindow(of: root) == nil {
        guard let menuBar = attribute(root, kAXMenuBarAttribute) else {
            fail("Gemini has no menu bar", exitNoWindow)
        }
        guard let settingsItem = firstElement(from: [menuBar as! AXUIElement], where: {
            text($0, kAXRoleAttribute) == "AXMenuItem" && text($0, kAXTitleAttribute) == "Settings…"
        }) else {
            fail("Gemini has no Settings… menu item", exitNoWindow)
        }
        press(settingsItem)
        openedByUs = true
        _ = poll(30) { settingsWindow(of: root) != nil }
    }
    guard let sw = settingsWindow(of: root) else {
        fail("Gemini Settings window did not open", exitNoWindow)
    }
    defer {
        if openedByUs, let closeBtn = attribute(sw, kAXCloseButtonAttribute) {
            press(closeBtn as! AXUIElement)
        }
    }
    if text(sw, kAXTitleAttribute) != "Usage limits" {
        if let usageTab = firstElement(from: [sw], where: { text($0, kAXDescriptionAttribute) == "Usage limits" }) {
            press(usageTab)
            var parent = attribute(usageTab, kAXParentAttribute)
            for _ in 0..<3 {
                guard let pe = parent else { break }
                let axParent = pe as! AXUIElement
                press(axParent)
                AXUIElementSetAttributeValue(axParent, kAXSelectedAttribute as CFString, kCFBooleanTrue)
                parent = attribute(axParent, kAXParentAttribute)
            }
            _ = poll(30) { text(sw, kAXTitleAttribute) == "Usage limits" }
        }
    }
    var currentPct: Int?
    var weeklyPct: Int?
    _ = poll(30) {
        let (c, w) = collectUsagePercentages(in: sw)
        currentPct = c
        weeklyPct = w
        return c != nil || w != nil
    }
    if currentPct == nil && weeklyPct == nil {
        fail("could not read usage percentage from Gemini Settings", exitNoWindow)
    }
    var parts: [String] = []
    if let c = currentPct { parts.append("\"current_pct\":\(c)") }
    if let w = weeklyPct { parts.append("\"weekly_pct\":\(w)") }
    print("{\(parts.joined(separator: ","))}")
}

let arguments = CommandLine.arguments
if arguments.count < 3 {
    fail("usage: bridge-nudge-ax <bundle-id> nudge <chat-key> <state-file> <bootstrap> <text> | check | state | dump | usage", exitUsage)
}
if !AXIsProcessTrusted() {
    fail("Accessibility permission is not granted to the app running this command", 2)
}
guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: arguments[1]).first else {
    fail("\(arguments[1]) is not running", exitAppMissing)
}
let root = AXUIElementCreateApplication(app.processIdentifier)

switch arguments[2] {
case "nudge":
    nudge(arguments, app: app, root: root)
case "check":
    guard let window = reachableWindow(app: app, root: root) else {
        print("no window open; the next nudge opens one")
        exit(0)
    }
    if chatInput(in: window) == nil {
        // A settings or library page has no chat input; a nudge opens the chat through the Chats
        // or File menu first, so only a missing menu item means it could not.
        if menuItem(of: root, in: "File", titled: "New Chat") == nil {
            fail("no chat input in the window \"\(chatTitle(of: window))\" and no File > New Chat menu item", exitNoWindow)
        }
        print("no chat on screen (another page is open); the next nudge opens the chat")
        exit(0)
    }
    print("chat input found in \"\(chatTitle(of: window))\"")
case "state":
    let window = mainWindow(of: app, root: root) != nil
    print("display=\(displayAsleep() ? "asleep" : "awake") screen=\(screenLocked() ? "locked" : "unlocked") window=\(window ? "reachable" : "missing")")
case "dump":
    guard let window = mainWindow(of: app, root: root) else {
        fail("no window open", exitNoWindow)
    }
    _ = firstElement(from: [window]) { element in
        let role = text(element, kAXRoleAttribute)
        let label = text(element, kAXDescriptionAttribute)
        if role == "AXTextArea" || (role == "AXButton" && !label.isEmpty) {
            print("\(role) desc=\(label) help=\(text(element, kAXHelpAttribute)) value=\(inputValue(element).prefix(40))")
        }
        return false
    }
case "usage":
    readUsage(root: root)
default:
    fail("unknown command \(arguments[2])", exitUsage)
}
