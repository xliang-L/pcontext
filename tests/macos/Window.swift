// Only operate on a test process launched by desktop.py. Never request additional permissions.
import Cocoa
import ApplicationServices

let args = CommandLine.arguments
guard args.count == 4, let pid = Int32(args[1]),
      let app = NSRunningApplication(processIdentifier: pid),
      app.bundleIdentifier == "dev.pcontext.desktop"
else { print("Incorrect app identity"); exit(1) }

func visibleWindow() -> Int? {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                               kCGNullWindowID) as? [[String: Any]] ?? []
    for window in windows where window["kCGWindowOwnerPID"] as? Int32 == pid
        && window["kCGWindowLayer"] as? Int == 0 {
        if let id = window["kCGWindowNumber"] as? Int { return id }
    }
    return nil
}

guard let windowID = visibleWindow() else { print("Test window not visible"); exit(1) }
if args[2] != "-" && CGPreflightScreenCaptureAccess() {
    let capture = Process()
    capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    capture.arguments = ["-x", "-l", String(windowID), args[2]]
    try capture.run()
    capture.waitUntilExit()
    guard capture.terminationStatus == 0 else { exit(1) }
}
if args[3] != "standalone" { exit(0) }
guard AXIsProcessTrusted() else { print("SKIP close/reopen without Accessibility access"); exit(0) }

func attribute(_ element: AXUIElement, _ name: CFString) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name, &value) == .success else { return nil }
    return value
}
let testApp = AXUIElementCreateApplication(pid)
guard let window = attribute(testApp, kAXMainWindowAttribute as CFString)
        ?? (attribute(testApp, kAXWindowsAttribute as CFString) as? [AXUIElement])?.first,
      let close = attribute(window as! AXUIElement, kAXCloseButtonAttribute as CFString)
else { print("Unable to find the close button"); exit(1) }

let pressed = AXUIElementPerformAction(close as! AXUIElement, kAXPressAction as CFString)
Thread.sleep(forTimeInterval: 0.4)
guard pressed == .success, visibleWindow() == nil, !app.isTerminated else { exit(1) }
let event = NSAppleEventDescriptor(eventClass: AEEventClass(kCoreEventClass),
    eventID: AEEventID(kAEReopenApplication), targetDescriptor: NSAppleEventDescriptor(processIdentifier: pid),
    returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID))
_ = try event.sendEvent(options: [.noReply, .neverInteract, .dontRecord], timeout: 1)
Thread.sleep(forTimeInterval: 0.6)
guard visibleWindow() != nil else { print("Application did not reopen"); exit(1) }
print("OK window close, process remains active, reopen by PID")
