import NetScoutCore
import SwiftUI

/// The devices found, by type (click a type to filter the table) and, after
/// a scan with a tagged VLAN, by network first; what the
/// scan recognized and saved, and, fixed at the bottom, the scan target,
/// profile, start/stop and progress.
struct SidebarView: View {
    @Environment(ScanModel.self) private var model
    @Binding var typeFilter: DeviceType?
    @Binding var segmentFilter: ScanSegment?
    @ViewState private var savingName: String?
    @ViewState private var showingVLAN = false
    /// The sidebar's height: the scan panel turns compact when it is short,
    /// to leave room for the list.
    @ViewState private var height: CGFloat = 0

    /// Below this sidebar height the scan panel takes two rows.
    private static let compactBelow: CGFloat = 560
    private var compact: Bool { height > 0 && height < Self.compactBelow }

    var body: some View {
        List {
            if !model.hosts.isEmpty {
                let segments = model.segments
                if segments.isEmpty {
                    Section {
                        TypeRow(label: "Tutti", symbol: "square.grid.2x2", count: model.hosts.count,
                                selected: typeFilter == nil) { typeFilter = nil }
                        ForEach(typeCounts(Array(model.hosts.values)), id: \.type) { entry in
                            TypeRow(label: entry.type.label, symbol: entry.type.symbol, count: entry.count,
                                    selected: typeFilter == entry.type) {
                                typeFilter = typeFilter == entry.type ? nil : entry.type
                            }
                        }
                    } header: {
                        devicesHeader
                    }
                } else {
                    Section {
                        TypeRow(label: "Tutti", symbol: "square.grid.2x2", count: model.hosts.count,
                                selected: typeFilter == nil && segmentFilter == nil) {
                            typeFilter = nil
                            segmentFilter = nil
                        }
                    } header: {
                        devicesHeader
                    }
                    ForEach(segments, id: \.segment) { entry in
                        segmentSection(entry.segment, hosts: entry.hosts)
                    }
                }
            }

            if !model.hosts.isEmpty {
                notesSection
            }

            if let match = model.recognizedNetwork {
                Section("Rete riconosciuta") {
                    Button {
                        model.showProfile(id: match.profileId)
                    } label: {
                        Label {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Rete di «\(match.profileName)»")
                                if model.comparisonPending {
                                    Text("Confronto a fine scansione")
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                            }
                        } icon: {
                            Image(systemName: "checkmark.seal.fill").foregroundStyle(.green)
                        }
                    }
                    .buttonStyle(.plain)
                    .help(match.explanation + " Clic per aprire il profilo.")
                }
            }

            if model.hasFinishedScan {
                Section("Risultato") {
                    Button {
                        savingName = model.suggestedProfileName
                    } label: {
                        Label("Salva come profilo…", systemImage: "square.and.arrow.down")
                    }
                    Menu {
                        ForEach(model.profiles, id: \.id) { profile in
                            Button(profile.name) { model.compareScan(withProfile: profile.id) }
                        }
                    } label: {
                        Label("Confronta con profilo", systemImage: "arrow.left.arrow.right")
                    }
                    .disabled(model.profiles.isEmpty)
                    .help(model.profiles.isEmpty ? "Nessun profilo salvato" : "Trova le differenze rispetto a un profilo salvato")
                }
            }
        }
        .overlay {
            if model.hosts.isEmpty {
                Text(model.isScanning ? "Ricerca dei dispositivi…" : "I dispositivi trovati compariranno qui, divisi per tipo.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .padding()
            }
        }
        // The scan controls stay at the bottom, whatever the list's length,
        // and shrink to two rows when the window is short.
        .safeAreaInset(edge: .bottom, spacing: 0) { scanPanel }
        .background {
            GeometryReader { geometry in
                Color.clear
                    .onAppear { height = geometry.size.height }
                    .onChange(of: geometry.size.height) { height = $1 }
            }
        }
        .listStyle(.sidebar)
        .alert(
            "Salva come profilo",
            isPresented: Binding(get: { savingName != nil }, set: { if !$0 { savingName = nil } })
        ) {
            TextField("Nome", text: Binding(get: { savingName ?? "" }, set: { savingName = $0 }))
            Button("Salva") {
                if let name = savingName { model.saveScan(as: name) }
            }
            .disabled(savingName?.trimmingCharacters(in: .whitespaces).isEmpty ?? true)
            Button("Annulla", role: .cancel) {}
        } message: {
            Text("Salva i \(model.hosts.count) dispositivi trovati per confrontarli con le prossime scansioni.")
        }
    }

    /// A little larger than the other headings, and apart from its list.
    private var devicesHeader: some View {
        Text("Dispositivi")
            .font(.system(size: 13, weight: .semibold))
            .padding(.bottom, 6)
    }

    /// One network of a scan with a tagged VLAN: all its devices, then by
    /// type. A click filters the table to that network (and type).
    private func segmentSection(_ segment: ScanSegment, hosts: [Host]) -> some View {
        Section {
            TypeRow(label: "Tutti", symbol: segment.symbol, count: hosts.count,
                    selected: segmentFilter == segment && typeFilter == nil) {
                segmentFilter = segment
                typeFilter = nil
            }
            ForEach(typeCounts(hosts), id: \.type) { entry in
                let selected = segmentFilter == segment && typeFilter == entry.type
                TypeRow(label: entry.type.label, symbol: entry.type.symbol, count: entry.count,
                        selected: selected) {
                    segmentFilter = segment
                    typeFilter = selected ? nil : entry.type
                }
            }
        } header: {
            HStack(spacing: 6) {
                Text(segment.label)
                    .foregroundStyle(segment == .native ? Color.primary : segment.tint)
                if let network = model.network(of: segment) {
                    Text(network)
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
        }
    }

    /// Where the scan's notes go and, when there are some, the notes not
    /// saved yet.
    @ViewBuilder
    private var notesSection: some View {
        Section("Note") {
            if let id = model.scanNotesProfileID, let profile = model.profiles.first(where: { $0.id == id }) {
                Label {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Nel profilo «\(profile.name)»")
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Text("Passa sulla riga e clicca la matita, o scrivi nella scheda del dispositivo.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                } icon: {
                    Image(systemName: "pencil")
                        .foregroundStyle(.tint)
                }
                .help("Le note scritte su questa scansione vanno nel profilo «\(profile.name)»")
                if model.hasUnsavedNotes(profile: id) {
                    UnsavedNotesBar(profile: id, shortcut: true)
                }
            } else {
                Label {
                    Text(model.hasFinishedScan
                        ? "Per scrivere note, salva la scansione come profilo."
                        : "Le note si potranno scrivere a scansione finita, salvandola come profilo, o subito se la rete è già in un profilo.")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: "pencil.slash").foregroundStyle(.tertiary)
                }
            }
        }
    }

    /// What to scan and how, the start button and the progress.
    private var scanPanel: some View {
        Group {
            if compact { compactScanPanel } else { fullScanPanel }
        }
        .padding(compact ? 8 : 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.bar)
        .overlay(alignment: .top) { Divider() }
        .animation(.snappy, value: compact)
    }

    private var fullScanPanel: some View {
        @Bindable var model = model
        return VStack(alignment: .leading, spacing: 8) {
            Text("Rete").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            if !model.networks.isEmpty {
                Picker("Interfaccia", selection: interfaceChoice) {
                    interfaceOptions
                }
                .labelsHidden()
            }
            targetField
            if model.vlan.isAvailable {
                VLANOptions(vlan: model.vlan)
            }
            profilePicker
            HStack(spacing: 6) {
                scanButton
                if showsReset {
                    resetButton
                }
            }
            .controlSize(.large)
            .padding(.top, 2)
            if let p = model.progress {
                ProgressInfo(progress: p, running: model.isScanning)
            }
        }
    }

    /// The same controls in two rows: the interface goes in a menu beside the
    /// destination, the start button beside the profile.
    private var compactScanPanel: some View {
        @Bindable var model = model
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 4) {
                targetField
                if !model.networks.isEmpty {
                    Menu {
                        Picker("Interfaccia", selection: interfaceChoice) {
                            interfaceOptions
                        }
                        .pickerStyle(.inline)
                        .labelsHidden()
                    } label: {
                        Image(systemName: "network")
                    }
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                    .help("Scegli l'interfaccia di rete")
                }
                if model.vlan.isAvailable {
                    vlanButton
                }
            }
            HStack(spacing: 6) {
                profilePicker
                scanButton
                    .fixedSize()
                if showsReset {
                    resetButton
                }
            }
            if let p = model.progress {
                ProgressInfo(progress: p, running: model.isScanning, compact: true)
            }
        }
    }

    /// The VLAN options in a popover, for the compact panel; filled when a
    /// VLAN is scanned too.
    private var vlanButton: some View {
        Button {
            showingVLAN.toggle()
        } label: {
            Image(systemName: model.vlan.isOn ? "tag.fill" : "tag")
                .foregroundStyle(model.vlan.problem != nil ? AnyShapeStyle(.orange) : AnyShapeStyle(.primary))
        }
        .buttonStyle(.borderless)
        .help(model.vlan.isOn && !model.vlan.selected.isEmpty
              ? "Scansiona anche \(model.vlan.tags.map { "VLAN \($0)" }.joined(separator: ", "))"
              : "Scansiona anche VLAN taggate")
        .popover(isPresented: $showingVLAN, arrowEdge: .trailing) {
            VLANOptions(vlan: model.vlan)
                .padding(14)
                .frame(width: 280)
        }
    }

    @ViewBuilder
    private var interfaceOptions: some View {
        ForEach(model.networks, id: \.self) { net in
            Text("\(net.interface) · \(net.cidr)").tag(Self.choice(net))
        }
        if !model.networks.contains(where: { $0.cidr == model.target }) {
            Text("Personalizzata").tag("")
        }
    }

    /// The picker's selection is the interface with its network, not the
    /// network alone: Wi-Fi and Ethernet on the same network are two choices.
    private var interfaceChoice: Binding<String> {
        Binding {
            model.networks
                .first { $0.cidr == model.target && $0.interface == model.interface }
                .map(Self.choice) ?? ""
        } set: { choice in
            guard let net = model.networks.first(where: { Self.choice($0) == choice }) else { return }
            model.interface = net.interface
            model.target = net.cidr
        }
    }

    private static func choice(_ net: NetworkInfo) -> String { "\(net.interface) \(net.cidr)" }

    private var targetField: some View {
        @Bindable var model = model
        return TextField("Destinazione", text: $model.target, prompt: Text("192.168.1.0/24"))
            .textFieldStyle(.roundedBorder)
            .onSubmit { model.startScan() }
    }

    private var profilePicker: some View {
        @Bindable var model = model
        return Picker("Profilo", selection: $model.profile) {
            ForEach([ScanProfile.quick, .standard, .deep], id: \.self) { p in
                Text(p.label).tag(p)
            }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
    }

    private var running: Bool { model.isScanning || model.isStarting }

    private var scanButton: some View {
        Button {
            running ? model.cancel() : model.startScan()
        } label: {
            Label(
                model.isStarting ? (compact ? "Ferma" : "Ferma attivazione VLAN")
                    : model.isScanning ? "Ferma"
                    // Stopped while the helper was still making the
                    // interface: it answers within its own time limit.
                    : model.vlan.isPreparing ? (compact ? "Attendi…" : "Chiusura dell'attivazione…")
                    : (compact ? "Avvia" : "Avvia scansione"),
                systemImage: running ? "stop.fill" : "play.fill"
            )
            .frame(maxWidth: compact ? nil : .infinity)
        }
        .buttonStyle(.borderedProminent)
        .tint(running ? .red : .accentColor)
        .disabled(!running && model.vlan.isPreparing)
        .help(model.isStarting ? "Interrompi l'attivazione della VLAN: la scansione non parte" : "")
    }

    /// Offered when not scanning and the VLAN settings are not as at launch.
    private var showsReset: Bool {
        !running && !model.vlan.isPreparing && (model.vlan.isAvailable || !model.vlan.active.isEmpty)
    }

    private var resetButton: some View {
        Button {
            model.resetVLAN()
        } label: {
            Label("Reset VLAN", systemImage: "arrow.counterclockwise")
                .labelStyle(.iconOnly)
        }
        .buttonStyle(.bordered)
        .disabled(!model.vlan.canReset)
        .help(model.vlan.active.isEmpty
              ? "Reset VLAN: toglie «Abilita VLAN scan» e azzera le impostazioni VLAN"
              : "Reset VLAN: toglie «Abilita VLAN scan», azzera le impostazioni VLAN e rimuove dal Mac \(model.vlan.active.map(\.interface).joined(separator: ", "))")
    }

    private func typeCounts(_ hosts: [Host]) -> [(type: DeviceType, count: Int)] {
        let counts = Dictionary(grouping: hosts) { (h: Host) in h.deviceType }.mapValues(\.count)
        return DeviceType.allCases.compactMap { t in counts[t].map { (t, $0) } }
            .sorted { $0.count > $1.count }
    }
}

/// "Also tagged VLANs" on the scan's interface (shown only when it can
/// carry VLANs): the switch and, when on, the VLANs to tick and how the Mac
/// gets an address in them.
private struct VLANOptions: View {
    @Bindable var vlan: TaggedVLAN

    /// Past this many rows the list scrolls.
    private static let visibleRows = 6

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Toggle("Abilita VLAN scan", isOn: $vlan.enabled)
                .toggleStyle(.checkbox)
                .help("\(vlan.parent ?? "Questa porta") può ricevere VLAN taggate: scansiona anche quelle che arrivano sullo stesso cavo")
            if vlan.enabled {
                HStack(spacing: 6) {
                    Text(vlan.isDiscovering && vlan.discovered.isEmpty ? "Ricerca delle VLAN…" : "VLAN sul cavo")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer(minLength: 0)
                    if !vlan.discovered.isEmpty {
                        Button(Set(vlan.discovered.map(\.tag)).isSubset(of: vlan.selected) ? "Nessuna" : "Tutte") {
                            vlan.toggleAll()
                        }
                        .buttonStyle(.link)
                        .font(.caption)
                        .help("Spunta tutte le VLAN sentite sul cavo, o togli tutte le spunte")
                    }
                    if vlan.isDiscovering {
                        ProgressView()
                            .controlSize(.small)
                            .help("In ascolto su \(vlan.parent ?? "") per \(TaggedVLAN.listenSeconds) secondi")
                    } else {
                        Button {
                            vlan.discover()
                        } label: {
                            Image(systemName: "arrow.clockwise")
                        }
                        .buttonStyle(.borderless)
                        .help("Ascolta di nuovo il cavo per \(TaggedVLAN.listenSeconds) secondi")
                    }
                }
                if !vlan.listed.isEmpty {
                    tagList
                }
                TextField("Aggiungi tag", text: $vlan.typedTags, prompt: Text("Aggiungi tag (es. 24, 78)"))
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { vlan.addTypedTags() }
                    .help("ID di VLAN non sentite sul cavo (1–4094), separati da virgole; Invio per aggiungerle spuntate")
                if vlan.allowsManual {
                    Picker("Indirizzo", selection: $vlan.addressing) {
                        Text("DHCP").tag(TaggedVLAN.Addressing.dhcp)
                        Text("Fisso").tag(TaggedVLAN.Addressing.manual)
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .help("Come ottenere un indirizzo nella VLAN: dal suo DHCP o uno fisso scritto qui")
                    if vlan.addressing == .manual {
                        TextField("Indirizzo", text: $vlan.address, prompt: Text(vlan.suggestedAddress ?? "172.20.20.250/24"))
                            .textFieldStyle(.roundedBorder)
                            .help("Un indirizzo libero nella VLAN, con il prefisso della sua rete")
                    }
                } else {
                    Text("Con più VLAN l'indirizzo arriva dal DHCP di ciascuna: quelle senza DHCP vengono saltate e segnalate a fine scansione.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(2...4)
                }
                // Not fixedSize: measured at a tiny width for the window's
                // minimum size it would ask for one word per line and push
                // the whole scan panel below the window.
                status
                    .font(.caption)
                    .lineLimit(2...6)
            }
        }
    }

    /// A checkbox per VLAN heard or ticked.
    @ViewBuilder
    private var tagList: some View {
        let rows = VStack(alignment: .leading, spacing: 3) {
            ForEach(vlan.listed, id: \.self) { tag in
                Toggle(isOn: Binding(
                    get: { vlan.selected.contains(tag) },
                    set: { vlan.toggle(tag, on: $0) }
                )) {
                    Text(vlan.label(tag))
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .foregroundStyle(vlan.heard(tag) == nil ? .secondary : .primary)
                }
                .toggleStyle(.checkbox)
                .help(vlan.heard(tag) == nil ? "VLAN \(tag), aggiunta a mano (non sentita in quest'ascolto)" : vlan.label(tag))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        if vlan.listed.count > Self.visibleRows {
            ScrollView { rows }
                .frame(height: CGFloat(Self.visibleRows) * 21)
        } else {
            rows
        }
    }

    @ViewBuilder
    private var status: some View {
        if vlan.isPreparing {
            Text(vlan.effectiveAddressing == .dhcp
                 ? (vlan.preparingCount == 1 ? "Creazione dell'interfaccia e richiesta al DHCP…" : "Creazione di \(vlan.preparingCount) interfacce e richiesta ai loro DHCP…")
                 : "Creazione dell'interfaccia…")
                .foregroundStyle(.secondary)
        } else if !vlan.active.isEmpty {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(vlan.active, id: \.interface) { active in
                    HStack(alignment: .firstTextBaseline, spacing: 4) {
                        Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
                        Text("VLAN \(active.settings.tag) · \(active.interface) · \(active.ipv4) · rete \(active.cidr)")
                            .foregroundStyle(.secondary)
                            .textSelection(.enabled)
                    }
                }
                Button(vlan.active.count == 1 ? "Disattiva" : "Disattiva tutte") { vlan.deactivate() }
                    .buttonStyle(.link)
                    .help(vlan.active.count == 1 ? "Rimuovi l'interfaccia VLAN dal Mac" : "Rimuovi le interfacce VLAN dal Mac")
            }
        } else if vlan.isDiscovering {
            Text("In ascolto su \(vlan.parent ?? "") per \(TaggedVLAN.listenSeconds) secondi: \(vlan.discovered.count == 1 ? "1 VLAN trovata" : "\(vlan.discovered.count) VLAN trovate") finora.")
                .foregroundStyle(.secondary)
        } else if let problem = vlan.typedProblem {
            Text(problem).foregroundStyle(.orange)
        } else if let problem = vlan.discoveryProblem {
            Text(problem).foregroundStyle(.orange)
        } else if let problem = vlan.problem {
            Text(problem).foregroundStyle(.orange)
        } else {
            Text("NetScout crea le interfacce delle VLAN all'avvio della scansione e le rimuove quando le disattivi o chiudi l'app. La password di amministratore si chiede una volta sola.")
                .foregroundStyle(.secondary)
        }
    }
}

private struct ProgressInfo: View {
    let progress: NetScoutCore.Progress
    let running: Bool
    /// One line of figures, without the phase.
    var compact = false

    var body: some View {
        if compact {
            VStack(alignment: .leading, spacing: 4) {
                if running {
                    ProgressView(
                        value: Double(progress.scannedHosts),
                        total: Double(max(progress.totalHosts, 1))
                    )
                    .controlSize(.small)
                }
                Text("\(running ? progress.phase.label : "Completata") · \(progress.discoveredHosts)/\(progress.totalHosts) attivi · \(String(format: "%.1f", Double(progress.elapsedMs) / 1000)) s")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        } else {
            full
        }
    }

    private var full: some View {
        VStack(alignment: .leading, spacing: 6) {
            if running {
                ProgressView(
                    value: Double(progress.scannedHosts),
                    total: Double(max(progress.totalHosts, 1))
                )
            }
            Text(running ? progress.phase.label : "Completata")
                .font(.caption.weight(.semibold))
            Text("\(progress.discoveredHosts) attivi su \(progress.totalHosts) · \(progress.openPortsFound) porte aperte · \(String(format: "%.1f", Double(progress.elapsedMs) / 1000)) s")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .padding(.vertical, 2)
    }
}

private struct TypeRow: View {
    let label: String
    let symbol: String
    let count: Int
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack {
                Label(label, systemImage: symbol)
                Spacer()
                Text("\(count)")
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.vertical, 2)
        .listRowBackground(selected ? Color.accentColor.opacity(0.18) : Color.clear)
    }
}

/// "Not saved", with Discard and Save, for profile `profile`'s notes.
struct UnsavedNotesBar: View {
    @Environment(ScanModel.self) private var model
    let profile: String
    /// Save answers ⌘S (only one bar on screen may have it).
    var shortcut = false

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "pencil.circle.fill").foregroundStyle(.orange)
            Text("Non salvate").foregroundStyle(.orange)
            Spacer()
            Button("Annulla") { model.discardNotes(profile: profile) }
                .controlSize(.small)
            Button("Salva") { model.saveNotes(profile: profile) }
                .keyboardShortcut(shortcut ? KeyboardShortcut("s") : nil)
                .controlSize(.small)
                .buttonStyle(.borderedProminent)
                .help("Salva le note nel profilo (⌘S)")
        }
        .font(.callout)
    }
}
