import SwiftUI

struct ConnectionSheet: View {
    @ObservedObject var model: DirectoryModel
    @ObservedObject var profiles: ConnectionProfiles

    var body: some View {
        Group {
            if model.choosingSavedConnection {
                SavedConnectionPicker(model: model, profiles: profiles)
            } else {
                ConnectionForm(model: model, hasProfiles: !profiles.all.isEmpty)
            }
        }
        .padding(24)
        .frame(width: 510)
        .alert("The server certificate could not be verified", isPresented: $model.tlsWarning) {
            Button("Cancel", role: .cancel) {}
            Button("Connect Anyway", role: .destructive) { model.approveTLSException() }
        } message: {
            Text("macOS rejected the server certificate because its validity period exceeds the permitted maximum. Connecting anyway keeps TLS encryption but disables verification of the server's identity, which could expose your server credentials to an impersonating server. This exception applies only to the current connection and is never saved.")
        }
    }
}

private struct SavedConnectionPicker: View {
    @ObservedObject var model: DirectoryModel
    @ObservedObject var profiles: ConnectionProfiles

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Saved Connections").font(.title2).bold()
            Text("Choose a saved connection or create a new one.").font(.subheadline).foregroundStyle(.secondary)
            if profiles.all.isEmpty {
                VStack(spacing: 12) {
                    Image(systemName: "network").font(.largeTitle).foregroundStyle(.secondary)
                    Text("No Saved Connections").font(.headline)
                    Text("Create a connection.").foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity)
                .frame(height: 180)
            } else {
                List(profiles.all) { profile in
                    Button { model.choose(profile) } label: {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(profile.name).font(.headline)
                            Text(profile.server).font(.caption).foregroundStyle(.secondary)
                            Text(profile.username).font(.caption).foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .contextMenu {
                        Button("Connect") { model.choose(profile) }
                        Button("Remove connection", role: .destructive) { model.removeProfile(profile) }
                    }
                }
                .frame(height: 250)
            }
            HStack {
                Button("Cancel") { model.connectionSheet = false }
                    .keyboardShortcut(.cancelAction)
                Spacer()
                Button("New connection…") { model.newConnection() }
                    .keyboardShortcut(.defaultAction)
            }
        }
    }
}

private struct ConnectionForm: View {
    private enum Field { case server, username, password }

    @ObservedObject var model: DirectoryModel
    let hasProfiles: Bool
    @FocusState private var focus: Field?

    private var initialField: Field {
        if model.settings.server.isEmpty { return .server }
        return model.settings.username.isEmpty ? .username : .password
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Connect to server").font(.title2).bold()
            Form {
                TextField("Server", text: $model.settings.server, prompt: Text("ldaps://server:636"))
                    .focused($focus, equals: .server)
                TextField("Username", text: $model.settings.username)
                    .focused($focus, equals: .username)
                SecureField("Password", text: $model.settings.password)
                    .focused($focus, equals: .password)
                    .onSubmit { model.connect() }
            }
            HStack {
                if hasProfiles {
                    Button("Saved Connections") { model.showConnectionPicker() }
                }
                Spacer()
                Button("Cancel") { model.cancelConnectionSheet()}
									.keyboardShortcut(.cancelAction)
                Button("Connect") { model.connect() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(model.busy || model.settings.password.isEmpty)
            }
        }
        .defaultFocus($focus, initialField)
        .task {
            await Task.yield()
            focus = initialField
        }
    }
}

struct SaveConnectionSheet: View {
    @ObservedObject var model: DirectoryModel

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Save connection").font(.title2).bold()
            TextField("Connection name", text: $model.savedConnectionName)
                .textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button("Cancel") { model.cancelConnectionSheet()}
									.keyboardShortcut(.cancelAction)
                Button("Save") { model.saveCurrentConnection() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(model.savedConnectionName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(24)
        .frame(width: 460)
    }
}
