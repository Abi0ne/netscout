import Foundation
import NetScoutCore
import Observation
import SystemConfiguration

/// Tagged VLANs that reach the Mac on the same cable as the network in
/// access, scanned along with the scan's target.
///
/// They are offered when the interface chosen for the scan is an Ethernet
/// port that can carry VLANs, and ride on that port.
///
/// Turning the option on listens to the port for a while: the tags of the
/// frames other devices send there fill a list, with the network and the
/// devices seen in each VLAN, to tick one or more of (any tag can still be
/// added by hand).
///
/// The Mac only sees a tagged VLAN through a VLAN interface of its own:
/// NetScout creates `vlanN` on the port for each VLAN ticked, gives it an
/// address and from then on scans the VLAN's network like any other. With
/// one VLAN the address comes from its DHCP or is written here; with more,
/// from each one's DHCP, all asked at once. A VLAN whose DHCP does not
/// answer is left out of the scan, which goes on with the others: the scan
/// says so when it ends (see `Skipped`). The interfaces stay up after the
/// scan, so a deep scan or a terminal session to a device of a VLAN still
/// works, until the option is turned off, the VLAN is unticked or the app
/// quits.
///
/// Listening and creating interfaces both need an administrator: they go
/// through `VLANAgent`, started with the password the first time either is
/// needed and kept until NetScout quits, so the password is asked once per
/// session and nothing is left behind (even after a crash). An interface
/// made this way is not a network service: the system settings are never
/// touched, and a restart clears it.
@MainActor
@Observable
final class TaggedVLAN {
    enum Addressing: String, CaseIterable {
        case dhcp, manual
    }

    /// What one VLAN interface is made from.
    struct Settings: Equatable {
        var tag: Int
        var parent: String
        var addressing: Addressing
        /// Address and prefix, for manual addressing.
        var address: IPv4Interface?
    }

    /// A VLAN interface up and its network.
    struct Active: Equatable {
        let settings: Settings
        let interface: String
        let ipv4: String
        let cidr: String
    }

    /// A VLAN ticked but left out of the scan, and why.
    struct Skipped: Equatable {
        let tag: Int
        let reason: String
    }

    /// Not remembered between launches: every session starts with the
    /// option off and empty.
    var enabled = false {
        didSet {
            guard enabled != oldValue else { return }
            settingsChanged()
            if enabled { discover() } else { stopDiscovery() }
        }
    }
    /// The VLAN IDs ticked (1–4094).
    var selected: Set<Int> = [] {
        didSet { settingsChanged() }
    }
    /// Tags being written by hand, to add to the list.
    var typedTags = ""
    /// What is wrong with `typedTags`, once added.
    private(set) var typedProblem: String?
    /// The port the VLANs ride on: the scan's interface, when it can carry
    /// VLANs; `nil` hides the option.
    private(set) var parent: String? {
        didSet {
            guard parent != oldValue else { return }
            settingsChanged()
            discovered = []
            discoveryProblem = nil
            if enabled, parent != nil { discover() } else { stopDiscovery() }
        }
    }
    /// How the address is had, with one VLAN ticked; with more, always DHCP.
    var addressing = Addressing.dhcp {
        didSet { settingsChanged() }
    }
    /// The manual address with its prefix, e.g. "172.20.20.250/24".
    var address = "" {
        didSet { settingsChanged() }
    }

    /// The VLAN interfaces up, by tag.
    private(set) var active: [Active] = []
    private(set) var isPreparing = false
    /// How many VLANs are being brought up.
    private(set) var preparingCount = 0
    /// The ports of the Mac that can carry VLANs.
    private(set) var capable: Set<String> = []

    /// The VLANs heard on the port, by tag.
    private(set) var discovered: [DiscoveredVLAN] = []
    private(set) var isDiscovering = false
    /// Why the listening found nothing, if it did.
    private(set) var discoveryProblem: String?
    private var discovery: Task<Void, Never>?
    /// How long a listening lasts.
    static let listenSeconds = 30

    private var agent: VLANAgent?
    private var agentStarting: Task<VLANAgent, Error>?

    init() {
        // Settings remembered by earlier builds.
        for key in ["vlan.enabled", "vlan.tag", "vlan.addressing", "vlan.address", "vlan.parent"] {
            UserDefaults.standard.removeObject(forKey: key)
        }
        // What earlier sessions left in the temporary folder: the commands
        // directory of an agent long gone, markers of earlier builds.
        let files = FileManager.default
        let temporary = files.temporaryDirectory
        for name in (try? files.contentsOfDirectory(atPath: temporary.path(percentEncoded: false))) ?? []
        where name.hasPrefix("netscout-agent-") || name.hasPrefix("netscout-vlan-") {
            try? files.removeItem(at: temporary.appending(path: name))
        }
    }

    /// The tags in the list: those heard on the cable and those ticked.
    var listed: [Int] { Set(discovered.map(\.tag)).union(selected).sorted() }

    /// The tags ticked, in order.
    var tags: [Int] { selected.sorted() }

    /// A fixed address can be written: one VLAN at most is ticked.
    var allowsManual: Bool { selected.count <= 1 }

    /// How the addresses are had: DHCP whenever more than one VLAN is ticked.
    var effectiveAddressing: Addressing { allowsManual ? addressing : .dhcp }

    /// The settings of each VLAN ticked, or what is wrong with them.
    var settings: Result<[Settings], VLANError> {
        guard !selected.isEmpty else {
            return .failure(.invalid("Spunta almeno una VLAN."))
        }
        guard let parent else {
            return .failure(.invalid("L'interfaccia scelta non può ricevere VLAN taggate."))
        }
        var fixed: IPv4Interface?
        if effectiveAddressing == .manual {
            guard let iface = IPv4Interface(address), iface.prefix <= 30 else {
                return .failure(.invalid("Scrivi l'indirizzo con il prefisso, per esempio \(suggestedAddress ?? "172.20.20.250/24")."))
            }
            fixed = iface
        }
        return .success(tags.map { Settings(tag: $0, parent: parent, addressing: effectiveAddressing, address: fixed) })
    }

    /// The option is offered (the scan's interface can carry VLANs).
    var isAvailable: Bool { parent != nil }
    /// VLANs are scanned along with the target.
    var isOn: Bool { enabled && isAvailable }

    var problem: String? {
        guard isOn, case .failure(let error) = settings else { return nil }
        return error.localizedDescription
    }

    /// The VLAN `tag` as heard on the cable, if it was.
    func heard(_ tag: Int) -> DiscoveredVLAN? { discovered.first { $0.tag == tag } }

    /// "VLAN 69 · 172.20.20.x · 4 dispositivi", or "VLAN 69" if not heard.
    func label(_ tag: Int) -> String { heard(tag)?.label ?? "VLAN \(tag)" }

    /// A fixed address to suggest in the one VLAN ticked: .250 in the
    /// network heard most.
    var suggestedAddress: String? {
        guard selected.count == 1, let tag = selected.first else { return nil }
        return heard(tag)?.mainNetwork.map { "\($0).250/24" }
    }

    /// Tick or untick `tag`.
    func toggle(_ tag: Int, on: Bool) {
        if on { selected.insert(tag) } else { selected.remove(tag) }
    }

    /// Tick every VLAN heard, or untick all if they all are.
    func toggleAll() {
        let heard = Set(discovered.map(\.tag))
        if !heard.isEmpty, !heard.isSubset(of: selected) {
            selected.formUnion(heard)
        } else {
            selected = []
        }
    }

    /// Add the tags written by hand ("24, 78") to the list, ticked.
    func addTypedTags() {
        let words = typedTags.split(whereSeparator: { $0 == "," || $0 == " " || $0 == ";" })
        guard !words.isEmpty else { return }
        let tags = words.compactMap { Int($0) }.filter { (1...4094).contains($0) }
        guard tags.count == words.count else {
            typedProblem = "Il tag VLAN va da 1 a 4094 (più tag separati da virgole)."
            return
        }
        typedProblem = nil
        typedTags = ""
        selected.formUnion(tags)
    }

    /// Re-read which ports can carry VLANs; a port that no longer can (the
    /// cable or the dock was unplugged) stops being the parent.
    func refreshCapable() {
        let all = SCVLANInterfaceCopyAvailablePhysicalInterfaces() as NSArray as? [SCNetworkInterface] ?? []
        capable = Set(all.compactMap { SCNetworkInterfaceGetBSDName($0).map { $0 as String } })
        if let parent, !capable.contains(parent), !active.contains(where: { $0.settings.parent == parent }) {
            self.parent = nil
        }
    }

    /// The scan's interface changed to `interface`: the VLANs ride on it if
    /// it can. A target that is no interface's network (`nil`) and the VLANs'
    /// own interfaces leave the choice as it is.
    func follow(interface: String?) {
        guard let interface, !active.contains(where: { $0.interface == interface }) else { return }
        let carrying = active.contains { $0.settings.parent == interface }
        parent = capable.contains(interface) || carrying ? interface : nil
    }

    // MARK: Listening for VLANs

    /// Listen to the port for `listenSeconds`, filling `discovered` as the
    /// tags come (asking for the password if the agent is not running).
    func discover() {
        guard let parent else { return }
        discovery?.cancel()
        discovered = []
        discoveryProblem = nil
        isDiscovering = true
        discovery = Task { [weak self] in
            await self?.listen(on: parent)
        }
    }

    private func listen(on parent: String) async {
        do {
            let agent = try await agentReady()
            let path = try await agent.send(["listen", parent, String(Self.listenSeconds)])
            debugLog("vlan listen on \(parent): \(path)")
            let file = URL(filePath: path)
            while !Task.isCancelled {
                let text = (try? String(contentsOf: file, encoding: .utf8)) ?? ""
                discovered = DiscoveredVLAN.parse(text)
                if text.hasSuffix("end\n") || !agent.isAlive { break }
                try await Task.sleep(for: .seconds(1))
            }
            guard !Task.isCancelled else { return }
            if discovered.isEmpty {
                discoveryProblem = "Nessuna VLAN taggata sentita su \(parent) in \(Self.listenSeconds) secondi: scrivi i tag qui sotto."
            }
        } catch {
            guard !Task.isCancelled else { return }
            discoveryProblem = (error as? VLANError) == .cancelled
                ? "Ricerca delle VLAN annullata: password non inserita. Puoi scrivere i tag qui sotto."
                : "Ricerca delle VLAN non riuscita: \((error as? VLANError)?.detail ?? error.localizedDescription)"
        }
        isDiscovering = false
    }

    func stopDiscovery() {
        guard isDiscovering else { return }
        discovery?.cancel()
        discovery = nil
        isDiscovering = false
        if let agent { Task { _ = try? await agent.send(["quiet"]) } }
    }

    // MARK: The VLAN interfaces

    /// The VLAN interfaces up with the current settings: those already made,
    /// and new ones for the rest, all at once (asking for the administrator
    /// password if the agent is not running). `networks` are the other
    /// networks of the Mac: a VLAN network that overlaps one of them, or
    /// another VLAN's, is left out.
    ///
    /// With DHCP a VLAN that cannot be brought up (its DHCP does not answer,
    /// most often) is left out and comes back in `skipped`; the fixed
    /// address of a single VLAN that does not work throws instead, as it is
    /// something to correct before scanning.
    ///
    /// Once started, the interfaces are waited for even if the caller is
    /// cancelled, so that every one made is known and can be removed.
    func prepare(networks: [NetworkInfo]) async throws -> (active: [Active], skipped: [Skipped]) {
        let wanted = try settings.get()
        for old in active where !wanted.contains(old.settings) { remove(old) }
        let missing = wanted.filter { w in !active.contains { $0.settings == w } }
        guard !missing.isEmpty else { return (active, []) }

        let others = networks.map { (name: $0.interface, cidr: $0.cidr) }
        if let iface = missing.first?.address, let clash = Self.overlap(iface.network, others) {
            throw VLANError.overlap(iface.network.description, clash)
        }

        isPreparing = true
        preparingCount = missing.count
        defer {
            isPreparing = false
            preparingCount = 0
        }
        let agent = try await agentReady()
        // Unstructured: not cancelled along with the caller (see above).
        let pending = missing.map { settings in
            (settings, Task { try await Self.bringUp(settings, agent: agent) })
        }

        var skipped: [Skipped] = []
        var failure: VLANError?
        var made: [Active] = []
        for (settings, task) in pending {
            do {
                made.append(try await task.value)
            } catch {
                let reason = (error as? VLANError)?.detail ?? error.localizedDescription
                debugLog("vlan \(settings.tag) skipped: \(reason)")
                if settings.addressing == .manual {
                    failure = (error as? VLANError) ?? .failed(reason)
                } else {
                    skipped.append(Skipped(tag: settings.tag, reason: reason))
                }
            }
        }
        // In tag order, each against the Mac's networks and the VLANs kept.
        for new in made.sorted(by: { $0.settings.tag < $1.settings.tag }) {
            let taken = others.filter { $0.name != new.interface } + active.map { (name: "VLAN \($0.settings.tag)", cidr: $0.cidr) }
            guard let net = IPv4Interface(new.cidr), let clash = Self.overlap(net, taken) else {
                active.append(new)
                debugLog("vlan up: \(new)")
                continue
            }
            _ = try? await agent.send(["down", new.interface])
            if new.settings.addressing == .manual {
                failure = .overlap(new.cidr, clash)
            } else {
                skipped.append(Skipped(tag: new.settings.tag, reason: "la sua rete, \(new.cidr), si sovrappone a \(clash)"))
            }
        }
        active.sort { $0.settings.tag < $1.settings.tag }
        if let failure { throw failure }
        return (active, skipped.sorted { $0.tag < $1.tag })
    }

    /// Make the interface of one VLAN; its address and network.
    private static func bringUp(_ settings: Settings, agent: VLANAgent) async throws -> Active {
        // DHCP: up to 30 s for the lease, 10 s for the address to settle.
        let output = try await agent.send([
            "up", String(settings.tag), settings.parent, settings.addressing.rawValue,
            settings.address?.ip ?? "-", settings.address?.netmask ?? "-",
        ], timeout: .seconds(60))

        // "vlan0 172.20.20.250 0xffffff00".
        let fields = output.split(separator: " ").map(String.init)
        guard fields.count == 3, let mask = UInt32(fields[2].dropFirst(2), radix: 16),
              let iface = IPv4Interface(fields[1] + "/\(mask.nonzeroBitCount)") else {
            if let name = fields.first { _ = try? await agent.send(["down", name]) }
            throw VLANError.failed("risposta inattesa: \(output)")
        }
        // The address macOS gives itself when no DHCP answers.
        if fields[1].hasPrefix("169.254.") {
            _ = try? await agent.send(["down", fields[0]])
            throw VLANError.failed("nessuna risposta dal DHCP (solo un indirizzo 169.254 di ripiego)")
        }
        return Active(settings: settings, interface: fields[0], ipv4: fields[1], cidr: iface.network.description)
    }

    /// Remove every VLAN interface.
    func deactivate() {
        for old in active { remove(old) }
    }

    private func remove(_ old: Active) {
        debugLog("vlan down: \(old.interface)")
        active.removeAll { $0 == old }
        if let agent { Task { _ = try? await agent.send(["down", old.interface]) } }
    }

    /// Back to the settings of a new session: the option off, no tags,
    /// DHCP, and the VLAN interfaces removed. The helper keeps running, so
    /// the password is not asked again.
    func reset() {
        enabled = false
        stopDiscovery()
        deactivate()
        selected = []
        typedTags = ""
        typedProblem = nil
        addressing = .dhcp
        address = ""
        discovered = []
        discoveryProblem = nil
    }

    /// Something to reset: the option on, a tag, or a VLAN interface up.
    var canReset: Bool {
        enabled || !active.isEmpty || !selected.isEmpty || !typedTags.isEmpty || addressing != .dhcp || !address.isEmpty
    }

    /// NetScout is quitting: the agent removes what it made and exits.
    func shutdown() {
        agent?.stop()
        agent = nil
        active = []
    }

    /// The running agent, else a new one (one password prompt at a time).
    func agentReady() async throws -> VLANAgent {
        if let agent, agent.isAlive { return agent }
        agent = nil
        active = []
        if let agentStarting { return try await agentStarting.value }
        let starting = Task { try await VLANAgent.start() }
        agentStarting = starting
        defer { agentStarting = nil }
        let agent = try await starting.value
        self.agent = agent
        return agent
    }

    /// The interfaces of VLANs no longer wanted (unticked, or made with
    /// other settings) go.
    private func settingsChanged() {
        guard !active.isEmpty else { return }
        guard isOn, let wanted = try? settings.get() else { return deactivate() }
        for old in active where !wanted.contains(old.settings) { remove(old) }
    }

    /// The first of `networks` overlapping `net`, as "name (cidr)".
    private static func overlap(_ net: IPv4Interface, _ networks: [(name: String, cidr: String)]) -> String? {
        networks.first { other in
            guard let o = IPv4Interface(other.cidr) else { return false }
            let prefix = min(net.prefix, o.prefix)
            let mask: UInt32 = prefix == 0 ? 0 : ~0 << (32 - prefix)
            return net.address & mask == o.address & mask
        }.map { "\($0.name) (\($0.cidr))" }
    }
}

/// A VLAN heard on the cable: its tag, the devices that sent frames tagged
/// with it and the networks of their addresses.
struct DiscoveredVLAN: Identifiable, Equatable {
    let tag: Int
    /// Source MACs.
    var devices: Set<String> = []
    /// First three octets ("172.20.20") → frames seen, at least.
    var networks: [String: Int] = [:]

    var id: Int { tag }

    /// The network heard most, as its first three octets.
    var mainNetwork: String? { networks.max { $0.value < $1.value }?.key }

    /// "VLAN 69 · 172.20.20.x · 4 dispositivi".
    var label: String {
        let count = devices.count == 1 ? "1 dispositivo" : "\(devices.count) dispositivi"
        return (["VLAN \(tag)"] + (mainNetwork.map { ["\($0).x"] } ?? []) + [count]).joined(separator: " · ")
    }

    /// The agent's summary lines ("mac TAG MAC", "net TAG A.B.C COUNT"),
    /// by tag.
    static func parse(_ text: String) -> [DiscoveredVLAN] {
        var byTag: [Int: DiscoveredVLAN] = [:]
        for line in text.split(separator: "\n") {
            let f = line.split(separator: " ").map(String.init)
            guard f.count >= 3, let tag = Int(f[1]), (1...4094).contains(tag) else { continue }
            var vlan = byTag[tag] ?? DiscoveredVLAN(tag: tag)
            switch f[0] {
            case "mac": vlan.devices.insert(f[2])
            case "net" where f.count >= 4: vlan.networks[f[2]] = max(vlan.networks[f[2]] ?? 0, Int(f[3]) ?? 0)
            case "frames": break
            default: continue
            }
            byTag[tag] = vlan
        }
        return byTag.values.sorted { $0.tag < $1.tag }
    }
}

enum VLANError: LocalizedError, Equatable {
    case invalid(String)
    case cancelled
    case overlap(String, String)
    case failed(String)

    var errorDescription: String? {
        switch self {
        case .invalid(let message): message
        case .cancelled: "VLAN non attivata: password di amministratore non inserita."
        case .overlap(let net, let other): "La rete della VLAN, \(net), si sovrappone a \(other): è già raggiungibile senza VLAN."
        case .failed(let message): "Impossibile attivare la VLAN: \(message)"
        }
    }

    /// The message without "Impossibile attivare la VLAN".
    var detail: String {
        if case .failed(let message) = self { message } else { errorDescription ?? "" }
    }
}

/// An IPv4 address with its prefix length ("172.20.20.250/24").
struct IPv4Interface: Equatable, CustomStringConvertible {
    let address: UInt32
    let prefix: Int

    init?(_ text: String) {
        let parts = text.trimmingCharacters(in: .whitespaces).split(separator: "/")
        guard parts.count == 2, NameServers.isIPv4(String(parts[0])),
              let prefix = Int(parts[1]), (0...32).contains(prefix) else { return nil }
        self.address = ipValue(String(parts[0]))
        self.prefix = prefix
    }

    private init(address: UInt32, prefix: Int) {
        self.address = address
        self.prefix = prefix
    }

    private var mask: UInt32 { prefix == 0 ? 0 : ~0 << (32 - prefix) }

    var network: IPv4Interface { IPv4Interface(address: address & mask, prefix: prefix) }
    /// `ip` (dotted) is in this network.
    func contains(_ ip: String) -> Bool {
        NameServers.isIPv4(ip) && ipValue(ip) & mask == address & mask
    }
    var ip: String { Self.dotted(address) }
    var netmask: String { Self.dotted(mask) }
    var description: String { "\(ip)/\(prefix)" }

    private static func dotted(_ value: UInt32) -> String {
        [24, 16, 8, 0].map { String((value >> $0) & 0xff) }.joined(separator: ".")
    }
}
