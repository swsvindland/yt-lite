import Foundation
import Observation
import SwiftUI
#if ICLOUD_SYNC
import CloudKit
import os
#endif

/// iCloud sync: your subscriptions, History and where you stopped each video, the same on
/// every iPhone, iPad, Mac and Vision Pro signed in to your iCloud account (docs/apple.md,
/// "iCloud sync"). The Rust core keeps the records and merges them (last write wins, per
/// record); this moves them through CloudKit, a `CKSyncEngine` on one zone of your private
/// database. Only builds signed with iCloud have it (`YTLITE_ICLOUD = YES`, which needs a paid
/// developer team: Config.xcconfig); in the rest, Settings shows it as unavailable.
@Observable
@MainActor
final class CloudSync {
    static let shared = CloudSync()

    /// This build was signed with iCloud.
    static var isBuiltIn: Bool {
        #if ICLOUD_SYNC
        true
        #else
        false
        #endif
    }

    enum Account {
        case checking, available, noAccount, restricted, temporarilyUnavailable, unknown
    }

    var enabled: Bool = UserDefaults.standard.object(forKey: Keys.enabled) as? Bool ?? true {
        didSet {
            guard enabled != oldValue else { return }
            UserDefaults.standard.set(enabled, forKey: Keys.enabled)
            #if ICLOUD_SYNC
            if enabled { start() } else { stop() }
            #endif
        }
    }
    private(set) var account: Account = .checking
    /// When a fetch or send last reached iCloud.
    private(set) var lastSynced: Date? = UserDefaults.standard.object(forKey: Keys.lastSynced) as? Date
    private(set) var fetching = false
    private(set) var sending = false
    /// The last thing that went wrong, until a sync gets through.
    private(set) var problem: String?

    var syncing: Bool { fetching || sending }

    private enum Keys {
        static let enabled = "iCloudSync"
        static let lastSynced = "iCloudLastSynced"
    }

    #if ICLOUD_SYNC
    private var core: YtLite?
    private var container: CKContainer?
    /// The running engine, for the core's listener (any thread).
    private let current = CurrentEngine()
    private var lastFetch: Date?
    #endif

    /// Called once the core is up (AppModel).
    func attach(_ core: YtLite) {
        #if ICLOUD_SYNC
        self.core = core
        container = CKContainer.default()
        let current = current
        core.setSyncListener(listener: PendingChanges { current.engine?.queuePending() })
        _ = NotificationCenter.default.addObserver(forName: .CKAccountChanged, object: nil, queue: .main) { _ in
            Task { @MainActor in CloudSync.shared.accountChanged() }
        }
        refreshAccount()
        if enabled { start() }
        #endif
    }

    /// The app came to the foreground: catch up on what other devices did meanwhile
    /// (at most once a minute; pushes cover the rest while it's open).
    func appBecameActive() {
        #if ICLOUD_SYNC
        guard enabled, current.engine != nil else { return }
        refreshAccount()
        if let lastFetch, Date.now.timeIntervalSince(lastFetch) < 60 { return }
        syncNow()
        #endif
    }

    func syncNow() {
        #if ICLOUD_SYNC
        guard let engine = current.engine else { return }
        lastFetch = .now
        Task.detached(priority: .utility) { await engine.sync() }
        #endif
    }

    #if ICLOUD_SYNC
    private func start() {
        guard let core, let container, current.engine == nil else { return }
        do {
            let store = try CloudStore()
            let engine = CloudEngine(core: core, container: container, store: store) { report in
                Task { @MainActor in CloudSync.shared.handle(report) }
            }
            current.engine = engine
            syncNow()
        } catch {
            problem = "Couldn't keep iCloud's sync state: \(error.localizedDescription)"
        }
    }

    /// Sync off: what's here stays, and so does where the engine got to, so turning it back
    /// on catches up both ways.
    private func stop() {
        guard let engine = current.engine else { return }
        current.engine = nil
        fetching = false
        sending = false
        problem = nil
        Task.detached { await engine.stop() }
    }

    private func accountChanged() {
        refreshAccount()
        // The engine sees the change too (and reports it); this just makes it look now.
        syncNow()
    }

    private func refreshAccount() {
        guard let container else { return }
        Task {
            do {
                let status = try await container.accountStatus()
                account = switch status {
                case .available: .available
                case .noAccount: .noAccount
                case .restricted: .restricted
                case .temporarilyUnavailable: .temporarilyUnavailable
                default: .unknown
                }
            } catch {
                account = .unknown
            }
        }
    }

    private func handle(_ report: CloudEngine.Report) {
        switch report {
        case .fetching(let on):
            fetching = on
        case .sending(let on):
            sending = on
        case .synced:
            lastSynced = .now
            UserDefaults.standard.set(lastSynced, forKey: Keys.lastSynced)
            problem = nil
        case .applied(let subscriptions, let videos):
            AppModel.shared.syncedFromCloud(subscriptions: subscriptions, videos: videos)
        case .problem(let message):
            problem = message
        case .accountChanged:
            refreshAccount()
        }
    }
    #endif
}

#if ICLOUD_SYNC
/// The engine the core's listener talks to: swapped on the main actor, read from any thread.
private final class CurrentEngine: @unchecked Sendable {
    private let lock = NSLock()
    private var value: CloudEngine?

    var engine: CloudEngine? {
        get { lock.withLock { value } }
        set { lock.withLock { value = newValue } }
    }
}

/// The core says records changed, on whatever thread changed them, every few seconds while
/// something plays: wait a moment, then look once.
private final class PendingChanges: SyncListener, @unchecked Sendable {
    private let lock = NSLock()
    private var scheduled = false
    private let action: @Sendable () -> Void

    init(_ action: @escaping @Sendable () -> Void) {
        self.action = action
    }

    func syncChangesPending() {
        let schedule = lock.withLock {
            defer { scheduled = true }
            return !scheduled
        }
        guard schedule else { return }
        Task.detached(priority: .utility) { [self] in
            try? await Task.sleep(for: .seconds(2))
            lock.withLock { scheduled = false }
            action()
        }
    }
}

/// Moves the core's sync records through CloudKit. Each record is a `SyncRecord` CKRecord in
/// the YtLite zone: its name is the record's id (`sub/<channel>`, `video/<video>`), with the
/// fields `modified` and `payload`, which only the core reads. Nothing is ever deleted:
/// unsubscribing or clearing History is a state inside the record.
final class CloudEngine: CKSyncEngineDelegate, @unchecked Sendable {
    enum Report: Sendable {
        case fetching(Bool), sending(Bool), synced, problem(String)
        case applied(subscriptions: UInt32, videos: UInt32)
        case accountChanged
    }

    static let zoneID = CKRecordZone.ID(zoneName: "YtLite")
    static let recordType = "SyncRecord"
    /// Pending records come out of the core this many at a time (oldest first); the next
    /// ones once these are sent.
    private static let page: UInt32 = 500
    private static let log = Logger(subsystem: "local.ytlite", category: "icloud")

    private let core: YtLite
    private let store: CloudStore
    private let report: @Sendable (Report) -> Void
    private let lock = NSLock()
    private var engine: CKSyncEngine!
    private var firstSyncRunning = false
    /// Records iCloud refused for good this launch (not conflicts or outages): not offered
    /// again until the next one, so they can't loop.
    private var refused: Set<String> = []

    init(core: YtLite, container: CKContainer, store: CloudStore, report: @escaping @Sendable (Report) -> Void) {
        self.core = core
        self.store = store
        self.report = report
        let state = store.loadState()
        if state == nil {
            // A new device, or the state was dropped: what's in iCloud first, then everything here.
            store.needsReset = true
        }
        engine = CKSyncEngine(CKSyncEngine.Configuration(
            database: container.privateCloudDatabase,
            stateSerialization: state,
            delegate: self
        ))
    }

    /// Fetches what other devices changed, then sends what's pending here. The first time
    /// on this device or iCloud account, see `firstSync`.
    func sync() async {
        if store.needsReset {
            await firstSync()
            return
        }
        do {
            try await engine.fetchChanges()
            queuePending()
            try await engine.sendChanges()
            report(.synced)
        } catch {
            problem(error)
        }
    }

    func stop() async {
        await engine.cancelOperations()
    }

    /// The first sync with this iCloud account: make everything here pending (History from
    /// before sync included), fetch what's there, and only then send. Fetched records that
    /// match or beat the ones here stop being pending as they're applied, so only what iCloud
    /// lacks or has older goes up, and older records here can't overwrite newer ones there.
    private func firstSync() async {
        let start = lock.withLock {
            defer { firstSyncRunning = true }
            return !firstSyncRunning
        }
        guard start else { return }
        defer { lock.withLock { firstSyncRunning = false } }
        engine.state.add(pendingDatabaseChanges: [.saveZone(CKRecordZone(zoneID: Self.zoneID))])
        do {
            try resetIfNeeded()
            try await engine.fetchChanges()
            store.needsReset = false
            Self.log.info("first sync: fetched; what iCloud lacks or has older is pending")
            queuePending()
            try await engine.sendChanges()
            report(.synced)
        } catch {
            // Still to do: the next launch or trip to the foreground tries again.
            problem(error)
        }
    }

    /// Before anything is fetched in a first sync (by `firstSync`, or by a fetch the engine
    /// starts on its own): everything here becomes pending once. Resetting after a fetch
    /// would send back everything just fetched.
    private func resetIfNeeded() throws {
        try lock.withLock {
            guard store.needsReset, !store.resetDone else { return }
            try core.syncReset()
            store.resetDone = true
        }
    }

    /// Tells the engine which records are waiting to go out. Called (coalesced) when the core
    /// says something changed, and after each send: records whose copy here won a conflict,
    /// and those that didn't fit in the page, go next.
    func queuePending() {
        guard !store.needsReset else { return }
        let records: [SyncRecord]
        do {
            records = try core.syncPending(limit: Self.page)
        } catch {
            problem(error)
            return
        }
        guard !records.isEmpty else { return }
        let queued = Set(engine.state.pendingRecordZoneChanges.compactMap { change -> String? in
            if case .saveRecord(let id) = change { return id.recordName }
            return nil
        })
        let refused = lock.withLock { self.refused }
        let new = records
            .filter { !queued.contains($0.id) && !refused.contains($0.id) }
            .map { CKSyncEngine.PendingRecordZoneChange.saveRecord(Self.recordID($0.id)) }
        if !new.isEmpty {
            Self.log.debug("queued \(new.count) records")
            engine.state.add(pendingRecordZoneChanges: new)
        }
    }

    // MARK: CKSyncEngineDelegate

    func handleEvent(_ event: CKSyncEngine.Event, syncEngine: CKSyncEngine) async {
        switch event {
        case .stateUpdate(let update):
            store.saveState(update.stateSerialization)

        case .accountChange(let change):
            accountChanged(change.changeType)

        case .fetchedDatabaseChanges(let changes):
            if let gone = changes.deletions.first(where: { $0.zoneID == Self.zoneID }) {
                Self.log.info("zone deleted (\(String(describing: gone.reason), privacy: .public))")
                zoneGone()
            }

        case .fetchedRecordZoneChanges(let changes):
            do {
                try resetIfNeeded()
            } catch {
                problem(error)
            }
            // Deletions are ignored: records are never deleted, only changed.
            let records = changes.modifications.compactMap { change -> SyncRecord? in
                store.remember(change.record)
                return Self.syncRecord(change.record)
            }
            apply(records)
            report(.synced)

        case .sentRecordZoneChanges(let sent):
            handleSent(sent)

        case .sentDatabaseChanges(let sent):
            for failure in sent.failedZoneSaves {
                problem(failure.error)
            }

        case .willFetchChanges:
            report(.fetching(true))
        case .didFetchChanges:
            report(.fetching(false))
        case .willSendChanges:
            report(.sending(true))
        case .didSendChanges:
            report(.sending(false))

        case .didFetchRecordZoneChanges(let done):
            if let error = done.error, done.zoneID == Self.zoneID {
                if error.code == .zoneNotFound || error.code == .userDeletedZone {
                    zoneGone()
                } else {
                    problem(error)
                }
            }

        case .willFetchRecordZoneChanges:
            break
        @unknown default:
            break
        }
    }

    func nextRecordZoneChangeBatch(
        _ context: CKSyncEngine.SendChangesContext, syncEngine: CKSyncEngine
    ) async -> CKSyncEngine.RecordZoneChangeBatch? {
        let scope = context.options.scope
        let changes = syncEngine.state.pendingRecordZoneChanges.filter { scope.contains($0) }
        guard !changes.isEmpty else { return nil }
        let core = core, store = store
        return await CKSyncEngine.RecordZoneChangeBatch(pendingChanges: changes) { id in
            guard let record = try? core.syncRecord(id: id.recordName) else {
                // Not a record here (any more): nothing to send.
                syncEngine.state.remove(pendingRecordZoneChanges: [.saveRecord(id)])
                return nil
            }
            // iCloud wants its copy's system fields back, or it reports a conflict.
            let ck = store.serverRecord(id) ?? CKRecord(recordType: Self.recordType, recordID: id)
            ck["modified"] = record.modifiedMs
            ck["payload"] = record.payload
            return ck
        }
    }

    // MARK: Events

    private func handleSent(_ sent: CKSyncEngine.Event.SentRecordZoneChanges) {
        // What iCloud now holds is exactly what was sent: those are no longer pending, unless
        // they changed here again since.
        let saved = sent.savedRecords.compactMap { record -> SyncRecord? in
            store.remember(record)
            return Self.syncRecord(record)
        }
        if !saved.isEmpty {
            do {
                try core.syncMarkSent(records: saved)
                report(.synced)
            } catch {
                problem(error)
            }
        }

        var conflicts: [SyncRecord] = []
        var resend: [CKSyncEngine.PendingRecordZoneChange] = []
        var zoneMissing = false
        for failure in sent.failedRecordSaves {
            let id = failure.record.recordID
            switch failure.error.code {
            case .serverRecordChanged:
                // Another device's copy is there. The core keeps whichever is newer; if that's
                // ours, it's pending again and goes out with iCloud's system fields.
                if let server = failure.error.serverRecord {
                    store.remember(server)
                    if let record = Self.syncRecord(server) { conflicts.append(record) }
                }
            case .zoneNotFound, .userDeletedZone:
                zoneMissing = true
            case .unknownItem:
                // iCloud's copy is gone: send it as a new record.
                store.forget(id)
                resend.append(.saveRecord(id))
            case .networkFailure, .networkUnavailable, .zoneBusy, .serviceUnavailable,
                 .requestRateLimited, .notAuthenticated, .operationCancelled, .accountTemporarilyUnavailable:
                break // The engine tries these again itself.
            default:
                Self.log.error("\(id.recordName, privacy: .private(mask: .hash)) refused: \(failure.error.localizedDescription, privacy: .public)")
                _ = lock.withLock { refused.insert(id.recordName) }
                problem(failure.error)
            }
        }
        apply(conflicts)
        if zoneMissing { zoneGone() }
        if !resend.isEmpty { engine.state.add(pendingRecordZoneChanges: resend) }
        queuePending()
    }

    private func accountChanged(_ change: CKSyncEngine.Event.AccountChange.ChangeType) {
        // The engine resets its own state when the account changes; what it knew about the
        // old account's records goes too. What's here stays either way.
        switch change {
        case .signIn:
            Self.log.info("iCloud signed in")
            if store.needsReset { Task { await firstSync() } }
        case .switchAccounts:
            Self.log.info("iCloud account switched")
            store.forgetServer()
            Task { await firstSync() }
        case .signOut:
            Self.log.info("iCloud signed out")
            store.forgetServer()
        @unknown default:
            break
        }
        report(.accountChanged)
    }

    /// The zone is gone (deleted from another device, or iCloud data deleted in Settings):
    /// make it again and send everything here.
    private func zoneGone() {
        store.forgetRecords()
        engine.state.add(pendingDatabaseChanges: [.saveZone(CKRecordZone(zoneID: Self.zoneID))])
        do {
            try core.syncReset()
        } catch {
            problem(error)
        }
        queuePending()
    }

    private func apply(_ records: [SyncRecord]) {
        guard !records.isEmpty else { return }
        do {
            let applied = try core.syncApply(records: records)
            if applied.subscriptions > 0 || applied.videos > 0 {
                Self.log.info("applied \(applied.subscriptions) subscriptions, \(applied.videos) videos")
                report(.applied(subscriptions: applied.subscriptions, videos: applied.videos))
            }
        } catch {
            problem(error)
        }
    }

    private func problem(_ error: Error) {
        Self.log.error("\(String(describing: error), privacy: .public)")
        if let ck = error as? CKError {
            switch ck.code {
            case .notAuthenticated, .operationCancelled:
                return // Settings shows the account; cancelling is ours.
            case .networkUnavailable, .networkFailure:
                report(.problem("Can't reach iCloud. It syncs once you're back online."))
                return
            case .quotaExceeded:
                report(.problem("Your iCloud storage is full."))
                return
            case .badContainer, .missingEntitlement, .permissionFailure:
                report(.problem("This build's iCloud container isn't set up (docs/apple.md, iCloud sync)."))
                return
            default:
                break
            }
        }
        report(.problem(describe(error)))
    }

    private static func recordID(_ id: String) -> CKRecord.ID {
        CKRecord.ID(recordName: id, zoneID: zoneID)
    }

    private static func syncRecord(_ record: CKRecord) -> SyncRecord? {
        guard record.recordType == recordType, record.recordID.zoneID == zoneID,
              let modified = record["modified"] as? Int64,
              let payload = record["payload"] as? String
        else { return nil }
        return SyncRecord(id: record.recordID.recordName, modifiedMs: modified, payload: payload)
    }
}

/// What the engine keeps between launches, in `Application Support/yt-lite/icloud`: its state,
/// and iCloud's system fields for each record (sent back with every save, or it's a conflict).
/// Losing either is harmless: the engine fetches again, and conflicts settle themselves.
final class CloudStore: @unchecked Sendable {
    private let dir: URL
    private let lock = NSLock()
    private var records: [String: Data]
    private var saveScheduled = false

    private var stateURL: URL { dir.appendingPathComponent("engine-state.json") }
    private var recordsURL: URL { dir.appendingPathComponent("records.plist") }

    init() throws {
        dir = try AppModel.dataDirectory().appendingPathComponent("icloud", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent("records.plist")
        records = (try? PropertyListDecoder().decode([String: Data].self, from: Data(contentsOf: url))) ?? [:]
    }

    /// The first sync with this account is still to do (reset, fetch, then send).
    var needsReset: Bool {
        get { UserDefaults.standard.bool(forKey: "iCloudNeedsReset") }
        set {
            UserDefaults.standard.set(newValue, forKey: "iCloudNeedsReset")
            if newValue { resetDone = false }
        }
    }

    /// That first sync's `syncReset()` is done (it stays done if the fetch is interrupted:
    /// the pending marks are in the database).
    var resetDone: Bool {
        get { UserDefaults.standard.bool(forKey: "iCloudResetDone") }
        set { UserDefaults.standard.set(newValue, forKey: "iCloudResetDone") }
    }

    func loadState() -> CKSyncEngine.State.Serialization? {
        guard let data = try? Data(contentsOf: stateURL) else { return nil }
        return try? JSONDecoder().decode(CKSyncEngine.State.Serialization.self, from: data)
    }

    func saveState(_ state: CKSyncEngine.State.Serialization) {
        do {
            try JSONEncoder().encode(state).write(to: stateURL, options: .atomic)
        } catch {
            Logger(subsystem: "local.ytlite", category: "icloud").error("saving state: \(error)")
        }
    }

    func serverRecord(_ id: CKRecord.ID) -> CKRecord? {
        guard let data = lock.withLock({ records[id.recordName] }),
              let coder = try? NSKeyedUnarchiver(forReadingFrom: data)
        else { return nil }
        coder.requiresSecureCoding = true
        defer { coder.finishDecoding() }
        guard let record = CKRecord(coder: coder), record.recordID == id else { return nil }
        return record
    }

    func remember(_ record: CKRecord) {
        let coder = NSKeyedArchiver(requiringSecureCoding: true)
        record.encodeSystemFields(with: coder)
        coder.finishEncoding()
        lock.withLock { records[record.recordID.recordName] = coder.encodedData }
        scheduleSave()
    }

    func forget(_ id: CKRecord.ID) {
        lock.withLock { _ = records.removeValue(forKey: id.recordName) }
        scheduleSave()
    }

    /// iCloud's copies are gone (a deleted zone).
    func forgetRecords() {
        lock.withLock { records = [:] }
        scheduleSave()
    }

    /// Another account, or none: forget the old one's records, and sync anew next time.
    func forgetServer() {
        forgetRecords()
        needsReset = true
    }

    /// Writes the records a moment after the last change (they change in bursts).
    private func scheduleSave() {
        let schedule = lock.withLock {
            defer { saveScheduled = true }
            return !saveScheduled
        }
        guard schedule else { return }
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 2) { [self] in
            let snapshot = lock.withLock {
                saveScheduled = false
                return records
            }
            let encoder = PropertyListEncoder()
            encoder.outputFormat = .binary
            try? encoder.encode(snapshot).write(to: recordsURL, options: .atomic)
        }
    }
}
#endif

// MARK: - Settings

/// Settings: iCloud sync on or off, the iCloud account, and when it last synced.
struct CloudSyncSection: View {
    @State private var sync = CloudSync.shared

    var body: some View {
        Section {
            if CloudSync.isBuiltIn {
                Toggle("iCloud sync", isOn: $sync.enabled)
                if sync.enabled {
                    LabeledContent("iCloud account", value: accountText)
                    LabeledContent("Last synced") { lastSynced }
                    Button("Sync now") { sync.syncNow() }
                        .disabled(sync.syncing || sync.account != .available)
                }
            } else {
                Toggle("iCloud sync", isOn: .constant(false))
                    .disabled(true)
            }
        } header: {
            Text("iCloud")
        } footer: {
            VStack(alignment: .leading, spacing: 6) {
                if CloudSync.isBuiltIn {
                    Text("Keeps your subscriptions, History and where you stopped each video the same on every iPhone, iPad, Mac and Vision Pro signed in to your iCloud account. Downloads and settings stay on each device.")
                    if sync.enabled, let problem = sync.problem {
                        Label(problem, systemImage: "exclamationmark.icloud")
                            .foregroundStyle(.orange)
                    }
                } else {
                    Text("This copy of yt-lite was built without iCloud, which needs a paid Apple Developer team. See \"iCloud sync\" in docs/apple.md.")
                }
            }
        }
    }

    private var accountText: String {
        switch sync.account {
        case .checking: "Checking…"
        case .available: "Signed in"
        #if os(macOS)
        case .noAccount: "Not signed in (System Settings)"
        #else
        case .noAccount: "Not signed in (Settings)"
        #endif
        case .restricted: "Restricted"
        case .temporarilyUnavailable: "Needs attention (Settings)"
        case .unknown: "Unknown"
        }
    }

    @ViewBuilder private var lastSynced: some View {
        if sync.syncing {
            HStack(spacing: 6) {
                ProgressView().controlSize(.small)
                Text("Syncing…")
            }
        } else if let date = sync.lastSynced {
            TimelineView(.periodic(from: .now, by: 30)) { _ in
                Text(date, format: .relative(presentation: .named))
            }
        } else {
            Text("Not yet")
        }
    }
}
