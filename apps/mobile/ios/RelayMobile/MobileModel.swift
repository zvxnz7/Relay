import Foundation
import Combine
import UIKit
import UniformTypeIdentifiers

struct TrustedHost: Identifiable {
    let id: String
    let name: String
    let os: String
    let address: String?
}
struct LibraryItem: Identifiable {
    let id: String
    let name: String
    let directory: Bool
}
struct LibraryPage {
    var id = ""
    var path = ""
    var offset = 0
    var total = 0
    var items: [LibraryItem] = []
}

/// Owns the foreground controller. Blocking network requests use a serial worker.
final class MobileModel: ObservableObject {
    @Published var devices: [TrustedHost] = []
    @Published var hints: [HostHint] = []
    @Published var selected: TrustedHost?
    @Published var connected = false
    @Published var terminalActive = false
    @Published var pairingCode = ""
    @Published var showPairing = false
    @Published var error = ""
    @Published var detail = "Disconnected"
    @Published var size = CGSize.zero
    @Published var control = false
    @Published var clipboard = false
    @Published var files = false
    @Published var audio = false
    @Published var trackpad = false
    @Published var address = ""
    @Published var invitation = ""
    @Published var relayURL = ""
    @Published var ticket = ""
    @Published var relayToken = ""
    @Published var management = ""
    @Published var terminalText = ""
    @Published var libraries: [LibraryItem] = []
    @Published var page = LibraryPage()
    @Published var showLibraries = false
    @Published var showPage = false
    @Published var inbox: [URL] = []
    private(set) var bridge: RelayBridge?
    private let worker = DispatchQueue(label:"dev.relay.mobile.operations")
    private let inputQueue = DispatchQueue(label:"dev.relay.mobile.input",qos:.userInteractive)
    private let discovery = Discovery()
    private let directory: URL
    private var timer: Timer?
    private var foreground = false
    private var routes: [String: [String: Any]] = [:]
    private var selectedRoute: [String: Any]?
    private var pendingRoute: [String: Any]?
    private var terminalData = Data()
    private var pasteCount = 0
    private var outstandingInput = 0

    init() {
        directory = FileManager.default.urls(for:.applicationSupportDirectory,in:.userDomainMask)[0].appendingPathComponent("Relay",isDirectory:true)
        do {
            try FileManager.default.createDirectory(at:directory,withIntermediateDirectories:true)
            bridge = try RelayBridge(directory:directory)
            discovery.onChange = { [weak self] in self?.hints = $0 }
            discovery.onError = { [weak self] in self?.error = $0 }
            refreshDevices()
            timer = Timer.scheduledTimer(withTimeInterval:0.25,repeats:true) { [weak self] _ in self?.poll() }
        } catch { self.error = error.localizedDescription }
    }
    deinit { timer?.invalidate(); discovery.stop() }
    func active(_ active: Bool) {
        foreground = active
        if active { discovery.start(); pasteCount = UIPasteboard.general.changeCount }
        else { discovery.stop(); if connected { disconnect() }; if terminalActive { stopTerminal() } }
    }
    private func fast(_ command: [String: Any]) throws -> Any {
        guard let bridge else { throw RelayError("Relay is unavailable") }
        return try bridge.call(command)
    }
    func run(_ command: [String: Any], completion: ((Any) throws -> Void)? = nil) {
        guard let bridge else { error = "Relay is unavailable"; return }
        worker.async { [weak self] in
            do {
                let result = try bridge.call(command)
                DispatchQueue.main.async {
                    guard let self else { return }
                    do { try completion?(result) } catch { self.error = error.localizedDescription }
                }
            } catch { DispatchQueue.main.async { self?.error = error.localizedDescription } }
        }
    }
    private var enteredRoute: [String: Any]? {
        var route: [String: Any] = [:]
        let addr=address.trimmingCharacters(in:.whitespacesAndNewlines)
        if !addr.isEmpty { route["address"] = addr }
        if !relayURL.isEmpty || !ticket.isEmpty {
            var internet: [String: Any] = ["relayUrl":relayURL,"ticket":ticket]
            if !relayToken.isEmpty { internet["relayToken"] = relayToken }
            route["internet"] = internet
        }
        return route.isEmpty ? nil : route
    }
    private var routeValue: Any { selectedRoute as Any? ?? NSNull() }
    func refreshDevices() {
        run(["kind":"devices"]) { [weak self] value in
            guard let self, let list=value as? [[String:Any]] else { return }
            self.devices = list.compactMap {
                guard let id=$0["id"] as? String, let name=$0["name"] as? String else { return nil }
                return TrustedHost(id:id,name:name,os:$0["os"] as? String ?? "",address:$0["address"] as? String)
            }
        }
    }
    func select(_ device: TrustedHost) {
        if connected && selected?.id != device.id { disconnect() }
        if terminalActive && selected?.id != device.id { stopTerminal() }
        selected=device
        if let hint=hints.first(where: { $0.id == device.id }) { selectedRoute=["address":hint.address] }
        else { selectedRoute=routes[device.id] }
    }
    func useEnteredRoute(_ device: TrustedHost) {
        guard let route=enteredRoute else { select(device); return }
        select(device); selectedRoute=route; routes[device.id]=route
    }
    func useHint(_ hint: HostHint) { address=hint.address }
    func pairInvitation() {
        guard let route=enteredRoute, !invitation.isEmpty else { error="Enter a host address and invitation"; return }
        run(["kind":"pairInvitation","route":route,"invitation":invitation]) { [weak self] value in
            guard let self, let id=value as? String else { return }
            self.routes[id]=route; self.invitation=""; self.refreshDevices()
        }
    }
    func pairStart() {
        guard let route=enteredRoute else { error="Enter a host address or internet ticket"; return }
        pendingRoute=route
        run(["kind":"pairStart","route":route]) { [weak self] value in
            guard let self, let result=value as? [String:Any], let code=result["code"] as? String else { return }
            self.pairingCode=code; self.showPairing=true
        }
    }
    func pairConfirm() {
        let route=pendingRoute
        run(["kind":"pairConfirm"]) { [weak self] value in
            guard let self, let id=value as? String else { return }
            if let route { self.routes[id]=route }
            self.pendingRoute=nil; self.refreshDevices()
        }
    }
    func pairCancel() { pendingRoute=nil; run(["kind":"pairCancel"]) }
    func forget(_ device: TrustedHost) {
        if selected?.id == device.id { disconnect(); stopTerminal(); selected=nil; selectedRoute=nil }
        run(["kind":"forget","id":device.id]) { [weak self] _ in
            self?.routes.removeValue(forKey:device.id); self?.refreshDevices()
        }
    }
    func connect() {
        guard let selected else { error="Select a trusted device first"; return }
        let options: [String:Any] = ["control":control,"clipboard":clipboard,"files":files,"audio":audio]
        detail="Connecting"
        run(["kind":"connect","id":selected.id,"route":routeValue,"options":options]) { [weak self] _ in
            guard let self else { return }
            let state=try self.fast(["kind":"status"]) as? [String:Any] ?? [:]
            self.connected=state["connected"] as? Bool ?? false
            self.control=state["control"] as? Bool ?? false
            self.clipboard=state["clipboard"] as? Bool ?? false
            self.files=state["files"] as? Bool ?? false
            self.audio=state["audio"] as? Bool ?? false
            self.size=CGSize(width:CGFloat(state["width"] as? Int ?? 0),height:CGFloat(state["height"] as? Int ?? 0))
            self.detail=state["detail"] as? String ?? "Connected"
            self.pasteCount = -1
        }
    }
    func disconnect() {
        connected=false; detail="Disconnected"
        run(["kind":"disconnect"])
    }
    func input(_ event: [String: Any]) {
        guard connected && control, let bridge else { return }
        guard outstandingInput < 128 else { error="Input queue overflow. Session closed."; disconnect(); return }
        outstandingInput += 1
        inputQueue.async { [weak self] in
            do { _ = try bridge.call(["kind":"input","input":event]) }
            catch { DispatchQueue.main.async { if self?.connected == true { self?.error=error.localizedDescription; self?.disconnect() } } }
            DispatchQueue.main.async { if let self { self.outstandingInput=max(0,self.outstandingInput-1) } }
        }
    }
    func releaseInput() {
        guard connected && control, let bridge else { return }
        inputQueue.async { [weak self] in
            do { _ = try bridge.call(["kind":"releaseInput"]) }
            catch { DispatchQueue.main.async { if self?.connected == true { self?.error=error.localizedDescription; self?.disconnect() } } }
        }
    }
    func key(_ usage: Int, _ down: Bool) { input(["type":"key","usage":usage,"down":down]) }
    func manage(_ request: Any) {
        guard let selected else { error="Select a trusted device first"; return }
        run(["kind":"manage","id":selected.id,"route":routeValue,"request":request]) { [weak self] value in
            let data=try JSONSerialization.data(withJSONObject:value,options:[.prettyPrinted,.sortedKeys])
            self?.management=String(data:data,encoding:.utf8) ?? ""
        }
    }
    func startTerminal() {
        guard let selected else { error="Select a trusted device first"; return }
        run(["kind":"terminalStart","id":selected.id,"route":routeValue,"shell":"default","rows":30,"cols":80]) { [weak self] _ in
            self?.terminalData=Data(); self?.terminalText=""; self?.terminalActive=true
        }
    }
    func terminalInput(_ data: String) { run(["kind":"terminalInput","data":data]) }
    func stopTerminal() { terminalActive=false; run(["kind":"terminalStop"]) }
    func browseLibraries() { run(["kind":"library","request":["kind":"list"]]) }
    func browse(_ id: String, _ path: String, _ offset: Int = 0) {
        page.id=id; page.path=path; page.offset=offset
        run(["kind":"library","request":["kind":"browse","id":id,"path":path,"offset":offset]])
    }
    func download(_ id: String, _ path: String) {
        run(["kind":"library","request":["kind":"download","id":id,"path":path]])
    }
    func refreshInbox() {
        let root=directory.appendingPathComponent("inbox",isDirectory:true)
        inbox=((try? FileManager.default.contentsOfDirectory(at:root,includingPropertiesForKeys:[.isRegularFileKey])) ?? [])
            .filter { (try? $0.resourceValues(forKeys:[.isRegularFileKey]).isRegularFile) == true }
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
    }
    func upload(_ url: URL) {
        guard connected && files else { error="Connect with file exchange enabled first"; return }
        guard let bridge else { error="Relay is unavailable"; return }
        let scoped=url.startAccessingSecurityScopedResource()
        let root=directory.appendingPathComponent("outbox",isDirectory:true)
        worker.async { [weak self] in
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            do {
                let values=try url.resourceValues(forKeys:[.fileSizeKey,.isRegularFileKey,.isSymbolicLinkKey])
                guard values.isRegularFile == true, values.isSymbolicLink != true else { throw RelayError("Select a regular file") }
                guard let size=values.fileSize, size <= 1_073_741_824 else { throw RelayError("File exceeds 1 GiB or its size is unavailable") }
                let name=url.lastPathComponent
                _ = try bridge.call(["kind":"validateFileName","name":name])
                try FileManager.default.createDirectory(at:root,withIntermediateDirectories:true)
                let destination=root.appendingPathComponent(name)
                guard !FileManager.default.fileExists(atPath:destination.path) else { throw RelayError("File already exists in outbox") }
                do {
                    try FileManager.default.copyItem(at:url,to:destination)
                    _ = try bridge.call(["kind":"upload","name":name])
                } catch {
                    if FileManager.default.fileExists(atPath:destination.path) {
                        do { try FileManager.default.removeItem(at:destination) }
                        catch let cleanup { throw RelayError("\(error.localizedDescription); could not remove staged copy: \(cleanup.localizedDescription)") }
                    }
                    throw error
                }
            } catch { DispatchQueue.main.async { self?.error=error.localizedDescription } }
        }
    }

    private func poll() {
        guard foreground, bridge != nil else { return }
        do {
            if connected {
                let state=try fast(["kind":"status"]) as? [String:Any] ?? [:]
                if state["connected"] as? Bool != true {
                    connected=false; detail=state["detail"] as? String ?? "Disconnected"; error=detail
                } else { detail=state["detail"] as? String ?? "Connected" }
                for _ in 0..<8 {
                    guard let event=try fast(["kind":"poll"]) as? [String:Any] else { break }
                    try received(event)
                }
                if clipboard { try syncPasteboard() }
            }
            if terminalActive {
                for _ in 0..<16 {
                    guard let event=try fast(["kind":"terminalPoll"]) as? [String:Any] else { break }
                    if event["kind"] as? String == "ended" {
                        terminalActive=false; error=event["detail"] as? String ?? "Terminal closed"; break
                    }
                    guard let encoded=event["data"] as? String, let data=Data(base64Encoded:encoded) else { continue }
                    if terminalData.count + data.count > 131072 { terminalData=Data() }
                    terminalData.append(data)
                    terminalText=(String(decoding:terminalData,as:UTF8.self))
                        .replacingOccurrences(of:"\u{001b}\\[[0-9;?]*[ -/]*[@-~]",with:"",options:.regularExpression)
                        .replacingOccurrences(of:"\r",with:"")
                }
            }
        } catch { self.error=error.localizedDescription }
    }
    private func received(_ event: [String:Any]) throws {
        switch event["kind"] as? String {
        case "clipboardText":
            guard clipboard, let text=event["text"] as? String else { return }
            UIPasteboard.general.string=text; pasteCount=UIPasteboard.general.changeCount
        case "clipboardImage":
            guard clipboard, let width=event["width"] as? Int, let height=event["height"] as? Int,
                  let encoded=event["rgba"] as? String, let data=Data(base64Encoded:encoded),
                  width > 0, height > 0, width <= 1048576 / height, data.count == width*height*4,
                  let provider=CGDataProvider(data:data as CFData),
                  let image=CGImage(width:width,height:height,bitsPerComponent:8,bitsPerPixel:32,bytesPerRow:width*4,
                      space:CGColorSpaceCreateDeviceRGB(),bitmapInfo:CGBitmapInfo(rawValue:CGImageAlphaInfo.last.rawValue | CGBitmapInfo.byteOrder32Big.rawValue),
                      provider:provider,decode:nil,shouldInterpolate:true,intent:.defaultIntent) else {
                throw RelayError("Invalid clipboard image")
            }
            UIPasteboard.general.image=UIImage(cgImage:image); pasteCount=UIPasteboard.general.changeCount
        case "libraries":
            libraries=(event["libraries"] as? [[String:Any]] ?? []).compactMap {
                guard let id=$0["id"] as? String, let name=$0["name"] as? String else { return nil }
                return LibraryItem(id:id,name:name,directory:true)
            }
            showLibraries=true
        case "page":
            let value=event["page"] as? [String:Any] ?? [:]
            page.total=value["total"] as? Int ?? 0
            page.items=(value["entries"] as? [[String:Any]] ?? []).compactMap {
                guard let path=$0["path"] as? String else { return nil }
                return LibraryItem(id:path,name:path,directory:$0["directory"] as? Bool ?? false)
            }
            showLibraries=false; showPage=true
        case "libraryError": error=event["message"] as? String ?? "Library unavailable"
        case "downloaded","receivedFile": refreshInbox()
        case "transfer": detail=event["message"] as? String ?? "File transfer"
        default: break
        }
    }
    private func syncPasteboard() throws {
        let board=UIPasteboard.general
        guard board.changeCount != pasteCount else { return }
        pasteCount=board.changeCount
        if let text=board.string, text.utf8.count <= 4*1024*1024 {
            _ = try fast(["kind":"clipboardText","text":text]); return
        }
        guard let image=board.image else { return }
        let source=image.size
        guard source.width > 0, source.height > 0 else { return }
        let scale=min(1,sqrt(1048576/(source.width*source.height)))
        let width=max(1,Int(source.width*scale)), height=max(1,Int(source.height*scale))
        let format=UIGraphicsImageRendererFormat(); format.scale=1
        let normalized=UIGraphicsImageRenderer(size:CGSize(width:width,height:height),format:format).image { _ in
            image.draw(in:CGRect(x:0,y:0,width:width,height:height))
        }
        guard let cg=normalized.cgImage else { return }
        var rgba=[UInt8](repeating:0,count:width*height*4)
        let success=rgba.withUnsafeMutableBytes { raw -> Bool in
            guard let context=CGContext(data:raw.baseAddress,width:width,height:height,bitsPerComponent:8,
                bytesPerRow:width*4,space:CGColorSpaceCreateDeviceRGB(),
                bitmapInfo:CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue) else { return false }
            context.draw(cg,in:CGRect(x:0,y:0,width:width,height:height)); return true
        }
        guard success else { throw RelayError("Could not read clipboard image") }
        for i in stride(from:0,to:rgba.count,by:4) where rgba[i+3] > 0 && rgba[i+3] < 255 {
            let a=Int(rgba[i+3])
            for c in 0..<3 { rgba[i+c]=UInt8(min(255,(Int(rgba[i+c])*255+a/2)/a)) }
        }
        _ = try fast(["kind":"clipboardImage","width":width,"height":height,"rgba":Data(rgba).base64EncodedString()])
    }
    func typeText(_ text: String) {
        guard text.count <= 128 else { error="Type up to 128 characters at once"; return }
        let base=Array("1234567890-=[]\\;'" + String(UnicodeScalar(96)!) + ",./"), upper=Array("!@#$%^&*()_+{}|:\"~<>?")
        let usages=[0x1e,0x1f,0x20,0x21,0x22,0x23,0x24,0x25,0x26,0x27,0x2d,0x2e,0x2f,0x30,0x31,0x33,0x34,0x35,0x36,0x37,0x38]
        var keys: [(Int,Bool)] = []
        for c in text {
            if let scalar=c.asciiValue, scalar >= 97 && scalar <= 122 { keys.append((Int(scalar)-97+4,false)) }
            else if let scalar=c.asciiValue, scalar >= 65 && scalar <= 90 { keys.append((Int(scalar)-65+4,true)) }
            else if let i=base.firstIndex(of:c) { keys.append((usages[i],false)) }
            else if let i=upper.firstIndex(of:c) { keys.append((usages[i],true)) }
            else if c == " " { keys.append((0x2c,false)) }
            else if c == "\n" { keys.append((0x28,false)) }
            else if c == "\t" { keys.append((0x2b,false)) }
            else { error="Use clipboard synchronization for non-US characters"; return }
        }
        for (usage,shift) in keys {
            if shift { key(0xe1,true) }; key(usage,true); key(usage,false); if shift { key(0xe1,false) }
        }
    }
    func shortcut(_ keys: [Int]) {
        for usage in keys { key(usage,true) }
        for usage in keys.reversed() { key(usage,false) }
    }
}
