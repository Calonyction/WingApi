// 使用系统中已打开的应用，只检查窗口状态并采集进程树的物理内存。
import AppKit
import ApplicationServices
import Darwin

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

func attribute(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, key as CFString, &value) == .success else { return nil }
    return value
}

func windows(_ pid: pid_t) -> [AXUIElement] {
    let app = AXUIElementCreateApplication(pid)
    return (attribute(app, kAXWindowsAttribute) as? [AXUIElement] ?? []).filter {
        attribute($0, kAXSubroleAttribute) as? String == kAXStandardWindowSubrole
    }
}

func minimized(_ window: AXUIElement) -> Bool {
    attribute(window, kAXMinimizedAttribute) as? Bool == true
}

func memory(_ pid: pid_t) -> (Int, UInt64) {
    var children = [pid_t](repeating: 0, count: 256)
    let count = proc_listchildpids(pid, &children, Int32(children.count * MemoryLayout<pid_t>.size))
    var usage = rusage_info_v2()
    let status = withUnsafeMutablePointer(to: &usage) { pointer in
        pointer.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
            proc_pid_rusage(pid, RUSAGE_INFO_V2, $0)
        }
    }
    var n = status == 0 ? 1 : 0
    var total = usage.ri_phys_footprint
    for child in children.prefix(Int(max(0, count))) where child > 0 {
        let (subCount, bytes) = memory(child)
        n += subCount
        total += bytes
    }
    return (n, total)
}

let clients = ["WingApi", "Postman", "Apifox"]
guard AXIsProcessTrusted() else { fail("需要辅助功能授权以验证最小化状态") }
let pids: [pid_t] = clients.map { name in
    let apps = NSWorkspace.shared.runningApplications.filter {
        $0.bundleURL?.lastPathComponent == name + ".app" && $0.activationPolicy == .regular
    }
    guard apps.count == 1 else { fail("请打开一个 \(name) 实例") }
    return apps[0].processIdentifier
}
let minimize = CommandLine.arguments.contains("--minimize")
let once = CommandLine.arguments.contains("--once")
for (name, pid) in zip(clients, pids) {
    let list = windows(pid)
    guard !list.isEmpty else { fail("\(name) 没有可验证的标准窗口") }
    for window in list where !minimized(window) && minimize {
        guard AXUIElementSetAttributeValue(window, kAXMinimizedAttribute as CFString, kCFBooleanTrue) == .success
            else { fail("无法最小化 \(name)") }
    }
}
print("seconds,client,windows,minimized,processes,footprintBytes")
let start = ProcessInfo.processInfo.systemUptime
for seconds in (once ? [2] : [30, 40, 50, 60, 70, 80, 90]) {
    Thread.sleep(forTimeInterval: max(0, Double(seconds) + start - ProcessInfo.processInfo.systemUptime))
    for (name, pid) in zip(clients, pids) {
        let list = windows(pid)
        let count = list.filter(minimized).count
        guard !list.isEmpty && count == list.count else { fail("\(name) 未全部最小化") }
        let (processes, bytes) = memory(pid)
        guard processes > 0 && bytes > 0 else { fail("\(name) 无法采样") }
        print("\(seconds),\(name),\(list.count),\(count),\(processes),\(bytes)")
    }
    fflush(stdout)
}
