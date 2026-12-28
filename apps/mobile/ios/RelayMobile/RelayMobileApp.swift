import SwiftUI
import UniformTypeIdentifiers

@main
struct RelayMobileApp: App {
    @StateObject private var model = MobileModel()
    @Environment(\.scenePhase) private var phase
    @State private var tab = 0
    @State private var desktop = false

    var body: some Scene {
        WindowGroup {
            TabView(selection:$tab) {
                DevicesView(model:model,tab:$tab)
                    .tabItem { Label("Devices",systemImage:"network") }.tag(0)
                DesktopSetup(model:model,desktop:$desktop,tab:$tab)
                    .tabItem { Label("Desktop",systemImage:"display") }.tag(1)
                FilesView(model:model)
                    .tabItem { Label("Files",systemImage:"folder") }.tag(2)
                ManagementView(model:model)
                    .tabItem { Label("Manage",systemImage:"chart.xyaxis.line") }.tag(3)
            }
            .preferredColorScheme(.dark)
            .fullScreenCover(isPresented:$desktop) {
                if let bridge=model.bridge {
                    DesktopScreen(model:model,bridge:bridge,shown:$desktop)
                }
            }
            .onChange(of:model.connected) { connected in if connected { desktop=true } else { desktop=false } }
            .onChange(of:phase) { value in
                if value == .active { model.active(true) }
                else if value == .background { model.active(false) }
            }
            .onAppear { model.active(true) }
            .alert("Compare pairing codes",isPresented:$model.showPairing) {
                Button("Codes match") { model.pairConfirm() }
                Button("Cancel",role:.cancel) { model.pairCancel() }
            } message: { Text("Confirm only if the host shows this code.\n\n\(model.pairingCode)") }
            .alert("Relay",isPresented:Binding(get:{ !model.error.isEmpty },set:{ if !$0 { model.error="" } })) {
                Button("OK",role:.cancel) { model.error="" }
            } message: { Text(model.error) }
        }
    }
}

private struct DevicesView: View {
    @ObservedObject var model: MobileModel
    @Binding var tab: Int
    @State private var forget: TrustedHost?

    var body: some View {
        NavigationStack {
            List {
                Section("Trusted devices") {
                    if model.devices.isEmpty { Text("No trusted devices yet").foregroundStyle(.secondary) }
                    ForEach(model.devices) { device in
                        Button {
                            model.select(device); tab=1
                        } label: {
                            HStack {
                                Image(systemName:"desktopcomputer").foregroundStyle(.blue)
                                VStack(alignment:.leading) {
                                    Text(device.name).foregroundStyle(.primary)
                                    Text(device.os).font(.caption).foregroundStyle(.secondary)
                                }
                                Spacer()
                                if model.selected?.id == device.id { Image(systemName:"checkmark.circle.fill").foregroundStyle(.blue) }
                            }
                        }
                        .swipeActions { Button("Forget",role:.destructive) { forget=device } }
                        Button("Use entered route") { model.useEnteredRoute(device); tab=1 }
                            .font(.caption)
                    }
                }
                Section("Nearby · unverified") {
                    if model.hints.isEmpty { Text("No hosts discovered").foregroundStyle(.secondary) }
                    ForEach(model.hints) { hint in
                        Button {
                            model.useHint(hint)
                            if let device=model.devices.first(where: { $0.id == hint.id }) {
                                model.useEnteredRoute(device); tab=1
                            }
                        } label: {
                            VStack(alignment:.leading) {
                                Text(hint.name)
                                Text(hint.address).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
                Section {
                    TextField("Host IP and port",text:$model.address)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    TextField("Self-hosted relay URL",text:$model.relayURL)
                        .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                    TextField("Internet ticket",text:$model.ticket)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    SecureField("Relay access token (optional)",text:$model.relayToken)
                    TextField("Host invitation (optional)",text:$model.invitation)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    Button("Pair with invitation") { model.pairInvitation() }
                    Button("Compare pairing codes") { model.pairStart() }
                } header: { Text("Pair a host") } footer: {
                    Text("Invitations are single use. For code pairing, compare the code on both devices.")
                }
            }
            .navigationTitle("Devices")
            .confirmationDialog("Remove trust?",isPresented:Binding(get:{ forget != nil },set:{ if !$0 { forget=nil } })) {
                Button("Forget device",role:.destructive) { if let forget { model.forget(forget) }; forget=nil }
                Button("Cancel",role:.cancel) { forget=nil }
            } message: { Text(forget?.name ?? "") }
        }
    }
}

private struct DesktopSetup: View {
    @ObservedObject var model: MobileModel
    @Binding var desktop: Bool
    @Binding var tab: Int
    var body: some View {
        NavigationStack {
            Form {
                Section("Host") {
                    if let selected=model.selected {
                        Label(selected.name,systemImage:"desktopcomputer")
                        if let bridge=model.bridge, model.connected {
                            Button("Open remote desktop") { _=bridge; desktop=true }
                            Button("Disconnect",role:.destructive) { model.disconnect() }
                        }
                    } else { Button("Select a trusted device") { tab=0 } }
                }
                if !model.connected {
                    Section {
                        Toggle("Allow keyboard and pointer",isOn:$model.control)
                        Toggle("Synchronize clipboard",isOn:$model.clipboard)
                        Toggle("Allow file exchange",isOn:$model.files)
                        Toggle("Play host audio",isOn:$model.audio)
                    } header: { Text("Session permissions") } footer: {
                        Text("The host also checks its own permissions before accepting a session.")
                    }
                    Section {
                        Button("Connect securely") { model.connect() }.disabled(model.selected == nil)
                    }
                }
                Section { Text(model.detail).foregroundStyle(.secondary) }
            }.navigationTitle("Remote desktop")
        }
    }
}

private struct DesktopScreen: View {
    @ObservedObject var model: MobileModel
    let bridge: RelayBridge
    @Binding var shown: Bool
    @State private var keyboard=false
    @State private var text=""
    @State private var keys=false
    var body: some View {
        VStack(spacing:0) {
            let session=model.sessionID ?? ""
            RemoteSurface(bridge:bridge,session:session,size:model.size,audio:model.audio,trackpad:model.trackpad,
                input:{ model.input($0,session:session) }, release:{ model.releaseInput(session:session) },
                failure:{ message in
                    guard model.sessionID == session else { return }
                    model.error=message; model.disconnect(); shown=false
                })
                .id(session)
                .background(.black)
            HStack {
                Button { shown=false } label: { Image(systemName:"chevron.down") }
                Spacer()
                Button { model.trackpad.toggle() } label: {
                    Label(model.trackpad ? "Trackpad":"Touch",systemImage:model.trackpad ? "hand.draw":"hand.point.up")
                }
                Button { keyboard=true } label: { Image(systemName:"keyboard") }.disabled(!model.control)
                Button { keys=true } label: { Image(systemName:"command") }.disabled(!model.control)
                Spacer()
                Button("End",role:.destructive) { model.disconnect(); shown=false }
            }.buttonStyle(.bordered).padding(8).background(Color(red:0.06,green:0.08,blue:0.12))
        }
        .background(.black).ignoresSafeArea(edges:.bottom)
        .onAppear { UIApplication.shared.isIdleTimerDisabled=true }
        .onDisappear { UIApplication.shared.isIdleTimerDisabled=false }
        .sheet(isPresented:$keyboard) {
            NavigationStack {
                TextEditor(text:$text).padding()
                    .navigationTitle("Remote keyboard")
                    .toolbar {
                        ToolbarItem(placement:.cancellationAction) { Button("Cancel") { keyboard=false; text="" } }
                        ToolbarItem(placement:.confirmationAction) {
                            Button("Type") { model.typeText(text); text=""; keyboard=false }
                        }
                    }
            }
        }
        .confirmationDialog("Special keys",isPresented:$keys) {
            Button("Escape") { model.shortcut([0x29]) }
            Button("Tab") { model.shortcut([0x2b]) }
            Button("Enter") { model.shortcut([0x28]) }
            Button("Backspace") { model.shortcut([0x2a]) }
            Button("Ctrl+C") { model.shortcut([0xe0,6]) }
            Button("Ctrl+V") { model.shortcut([0xe0,0x19]) }
            Button("Alt+Tab") { model.shortcut([0xe2,0x2b]) }
            Button("Ctrl+Alt+Delete") { model.shortcut([0xe0,0xe2,0x4c]) }
            Button("Cancel",role:.cancel) {}
        }
    }
}

private struct FilesView: View {
    @ObservedObject var model: MobileModel
    @State private var importing=false
    @State private var importSession: String?
    var body: some View {
        NavigationStack {
            List {
                if model.connected && model.files {
                    Section("Remote files") {
                        Button("Send a file") { importSession=model.sessionID; importing=true }
                        Button("Browse shared libraries") { model.browseLibraries() }
                    }
                } else {
                    Text("Connect with file exchange enabled to browse and send files.")
                        .foregroundStyle(.secondary)
                }
                Section("Received files") {
                    if model.inbox.isEmpty { Text("No files received").foregroundStyle(.secondary) }
                    ForEach(model.inbox,id:\.self) { url in
                        ShareLink(item:url) { Label(url.lastPathComponent,systemImage:"square.and.arrow.up") }
                    }
                }
            }
            .navigationTitle("Files")
            .onAppear { model.refreshInbox() }
            .fileImporter(isPresented:$importing,allowedContentTypes:[.data]) { result in
                switch result {
                case .success(let url): if let session=importSession { model.upload(url,session:session) }
                case .failure(let error): model.error=error.localizedDescription
                }
                importSession=nil
            }
            .sheet(isPresented:$model.showLibraries) {
                NavigationStack {
                    List(model.libraries) { item in
                        Button(item.name) { model.showLibraries=false; model.browse(item.id,"") }
                    }.navigationTitle("Shared libraries")
                    .toolbar { ToolbarItem(placement:.cancellationAction) { Button("Close") { model.showLibraries=false } } }
                }
            }
            .sheet(isPresented:$model.showPage) {
                NavigationStack {
                    List {
                        ForEach(model.page.items) { item in
                            Button {
                                let id=model.page.id
                                model.showPage=false
                                if item.directory { model.browse(id,item.id) }
                                else { model.download(id,item.id) }
                            } label: { Label(item.name,systemImage:item.directory ? "folder":"arrow.down.doc") }
                        }
                        if model.page.offset + model.page.items.count < model.page.total {
                            Button("Next page") {
                                let page=model.page; model.showPage=false
                                model.browse(page.id,page.path,page.offset+page.items.count)
                            }
                        }
                    }.navigationTitle("Shared files")
                    .toolbar { ToolbarItem(placement:.cancellationAction) { Button("Close") { model.showPage=false } } }
                }
            }
        }
    }
}

private struct ManagementView: View {
    @ObservedObject var model: MobileModel
    @State private var action="lock"
    @State private var confirm=false
    @State private var choose=false
    var body: some View {
        NavigationStack {
            List {
                if let host=model.selected {
                    Section("Host") { Text(host.name) }
                    Section("System") {
                        Button("Refresh monitor") { model.manage("monitor") }
                        Button("Power capabilities") { model.manage("powerCapabilities") }
                        Button("Scheduled actions") { model.manage("scheduledPower") }
                    }
                    Section("Power") { Button("Schedule power action") { choose=true } }
                    Section("Terminal") { NavigationLink("Open terminal") { TerminalView(model:model) } }
                    if !model.management.isEmpty {
                        Section("Result") {
                            Text(model.management).font(.system(.caption,design:.monospaced))
                                .textSelection(.enabled)
                        }
                    }
                } else { Text("Select a trusted device first.").foregroundStyle(.secondary) }
            }
            .navigationTitle("Management")
            .confirmationDialog("Power action",isPresented:$choose) {
                ForEach(["lock","sleep","hibernate","restart","shutdown"],id:\.self) { item in
                    Button(item.capitalized) { action=item; confirm=true }
                }
                Button("Cancel",role:.cancel) {}
            }
            .alert("Schedule \(action)?",isPresented:$confirm) {
                Button("Schedule in 10 seconds",role:.destructive) {
                    model.manage(["schedulePower":["action":action,"delaySeconds":10]])
                }
                Button("Cancel",role:.cancel) {}
            } message: { Text("The host must authorize the action.") }
        }
    }
}

private struct TerminalView: View {
    @ObservedObject var model: MobileModel
    @State private var command=""
    var body: some View {
        VStack {
            if model.terminalActive {
                ScrollView {
                    Text(model.terminalText.isEmpty ? "Waiting for output…" : model.terminalText)
                        .font(.system(.caption,design:.monospaced)).textSelection(.enabled)
                        .frame(maxWidth:.infinity,alignment:.leading).padding()
                }
                HStack {
                    TextField("Command",text:$command)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .onSubmit(send)
                    Button("Send",action:send)
                    Button("Ctrl+C") { model.terminalInput("\u{0003}") }
                }.padding()
                Button("Close terminal",role:.destructive) { model.stopTerminal() }
            } else {
                Text("Open an authorized interactive shell on the selected host.")
                    .foregroundStyle(.secondary).padding()
                Button("Start terminal") { model.startTerminal() }.buttonStyle(.borderedProminent)
            }
        }
        .navigationTitle("Terminal")
        .onDisappear { model.stopTerminal() }
    }
    private func send() { model.terminalInput(command+"\r"); command="" }
}
