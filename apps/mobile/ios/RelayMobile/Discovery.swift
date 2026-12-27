import Foundation
import Darwin

struct HostHint: Identifiable {
    let id: String
    let name: String
    let address: String
}

/// Bonjour advertisements are untrusted. The Rust connection layer pins identities.
final class Discovery: NSObject, NetServiceBrowserDelegate, NetServiceDelegate {
    private let browser = NetServiceBrowser()
    private var services: [ObjectIdentifier: NetService] = [:]
    private var hints: [ObjectIdentifier: HostHint] = [:]
    var onChange: (([HostHint]) -> Void)?
    var onError: ((String) -> Void)?

    override init() {
        super.init()
        browser.delegate = self
    }
    func start() { browser.searchForServices(ofType: "_relay._udp.", inDomain: "local.") }
    func stop() {
        browser.stop()
        for service in services.values { service.stop() }
        services.removeAll(); hints.removeAll(); onChange?([])
    }
    func netServiceBrowser(_ browser: NetServiceBrowser, didFind service: NetService, moreComing: Bool) {
        services[ObjectIdentifier(service)] = service
        service.delegate = self
        service.resolve(withTimeout: 5)
    }
    func netServiceBrowser(_ browser: NetServiceBrowser, didRemove service: NetService, moreComing: Bool) {
        let key = ObjectIdentifier(service)
        services.removeValue(forKey: key); hints.removeValue(forKey: key)
        onChange?(Array(hints.values))
    }
    func netServiceBrowser(_ browser: NetServiceBrowser, didNotSearch errorDict: [String: NSNumber]) {
        onError?("Local discovery unavailable. Enter a host address manually.")
    }
    func netService(_ sender: NetService, didNotResolve errorDict: [String: NSNumber]) {
        services.removeValue(forKey: ObjectIdentifier(sender))
    }
    func netServiceDidResolveAddress(_ sender: NetService) {
        guard let txt = sender.txtRecordData(),
              let bytes = NetService.dictionary(fromTXTRecord: txt)["id"],
              let id = String(data: bytes, encoding: .utf8), id.count == 64,
              id.allSatisfy({ $0.isHexDigit }), sender.port > 0 else { return }
        let addresses = (sender.addresses ?? []).compactMap { data -> (Int32, String)? in
            data.withUnsafeBytes { raw in
                guard let base = raw.baseAddress, raw.count >= MemoryLayout<sockaddr>.size else { return nil }
                let addr = base.assumingMemoryBound(to: sockaddr.self)
                var host = [CChar](repeating: 0, count: Int(NI_MAXHOST))
                guard getnameinfo(addr, socklen_t(raw.count), &host, socklen_t(host.count),
                                  nil, 0, NI_NUMERICHOST) == 0 else { return nil }
                return (Int32(addr.pointee.sa_family), String(cString: host))
            }
        }
        guard let address = addresses.first(where: { $0.0 == AF_INET }) ?? addresses.first else { return }
        let host = address.0 == AF_INET6 ? "[\(address.1)]" : address.1
        let key = ObjectIdentifier(sender)
        hints[key] = HostHint(id: id.lowercased(), name: sender.name, address: "\(host):\(sender.port)")
        onChange?(Array(hints.values))
    }
}