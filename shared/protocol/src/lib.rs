//! Wire contract between MIDAS agents and the server.
//!
//! Compatible changes (new optional fields or new message types) keep the
//! protocol version, because receivers skip unknown fields and ignore unknown
//! message types. Changing or removing the meaning of an existing field needs a
//! new version, negotiated through [`VersionRange::negotiate`].

use prost::Message;

pub mod directory;
pub mod domain;
pub mod enrollment;
pub mod patches;
pub mod policy;
pub mod quick;
pub mod recording;
pub mod remote;
pub mod restart;
pub mod script;
pub mod sessions;
pub mod terminal;
pub mod tools;
pub mod update;

/// Versions this build can speak.
pub const SUPPORTED: VersionRange = VersionRange { min: 1, max: 1 };
/// Upper bound for one encoded message, enforced on both ends of the socket.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
pub const CONNECT_PATH: &str = "/agent/connect";
pub const MAX_AGENT_VERSION_BYTES: usize = 64;
pub const MAX_PLATFORM_BYTES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionRange {
    pub min: u32,
    pub max: u32,
}

impl VersionRange {
    pub fn new(min: u32, max: u32) -> Option<Self> {
        (min >= 1 && min <= max).then_some(Self { min, max })
    }

    /// Highest version both sides support.
    pub fn negotiate(self, peer: Self) -> Option<u32> {
        let low = self.min.max(peer.min);
        let high = self.max.min(peer.max);
        (low <= high).then_some(high)
    }

    pub fn contains(self, version: u32) -> bool {
        (self.min..=self.max).contains(&version)
    }
}

#[derive(Clone, PartialEq, Message)]
pub struct Envelope {
    #[prost(
        oneof = "Body",
        tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80"
    )]
    pub body: Option<Body>,
}

// The welcome comes once per connection, so its size does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, PartialEq, prost::Oneof)]
pub enum Body {
    #[prost(message, tag = "1")]
    Hello(Hello),
    #[prost(message, tag = "2")]
    Welcome(Welcome),
    #[prost(message, tag = "3")]
    Reject(Reject),
    #[prost(message, tag = "4")]
    Ping(Ping),
    #[prost(message, tag = "5")]
    Pong(Pong),
    #[prost(message, tag = "6")]
    DirectoryAssignment(DirectoryAssignment),
    #[prost(message, tag = "7")]
    DirectoryReport(DirectoryReport),
    #[prost(message, tag = "8")]
    MetricsBatch(MetricsBatch),
    #[prost(message, tag = "9")]
    MetricsAck(MetricsAck),
    #[prost(message, tag = "10")]
    InventoryUpdate(InventoryUpdate),
    #[prost(message, tag = "11")]
    InventoryAck(InventoryAck),
    #[prost(message, tag = "12")]
    HealthReport(HealthReport),
    #[prost(message, tag = "13")]
    HealthAck(HealthAck),
    #[prost(message, tag = "14")]
    PolicyAssignment(PolicyAssignment),
    #[prost(message, tag = "15")]
    RefreshRequest(RefreshRequest),
    #[prost(message, tag = "16")]
    DirectoryChunk(DirectoryChunk),
    #[prost(message, tag = "17")]
    SessionRequest(sessions::SessionRequest),
    #[prost(message, tag = "18")]
    SessionReport(sessions::SessionReport),
    #[prost(message, tag = "19")]
    RemotePrepare(remote::Prepare),
    #[prost(message, tag = "20")]
    RemoteChallenge(remote::Challenge),
    #[prost(message, tag = "21")]
    RemoteDeliver(remote::Deliver),
    #[prost(message, tag = "22")]
    RemoteRevoke(remote::Revoke),
    #[prost(message, tag = "23")]
    RemoteAck(remote::Ack),
    #[prost(message, tag = "24")]
    MediaOffer(remote::MediaOffer),
    #[prost(message, tag = "25")]
    MediaAnswer(remote::MediaAnswer),
    /// A renewal of the active grant, chained to the last one.
    #[prost(message, tag = "26")]
    RemoteRenew(remote::Deliver),
    #[prost(message, tag = "27")]
    RemoteRenewed(remote::Ack),
    /// The agent ended the session itself, and why.
    #[prost(message, tag = "28")]
    RemoteEnded(remote::Ended),
    /// One clipboard or file transfer of the active session, for the audit; never its content.
    #[prost(message, tag = "29")]
    RemoteTransfer(remote::TransferReport),
    /// A chat message of the active session: from the operator to the agent, or from the
    /// signed-in user to the server.
    #[prost(message, tag = "30")]
    RemoteChat(remote::Chat),
    #[prost(message, tag = "31")]
    ScriptPrepare(script::Prepare),
    #[prost(message, tag = "32")]
    ScriptChallenge(script::Challenge),
    #[prost(message, tag = "33")]
    ScriptDeliver(script::Deliver),
    #[prost(message, tag = "34")]
    ScriptPiece(script::Piece),
    #[prost(message, tag = "35")]
    ScriptStarted(script::Started),
    #[prost(message, tag = "36")]
    ScriptOutput(script::Output),
    #[prost(message, tag = "37")]
    ScriptEnded(script::Ended),
    #[prost(message, tag = "38")]
    ScriptCancel(script::Cancel),
    /// Asks what the agent knows of an earlier run; answered by its state.
    #[prost(message, tag = "39")]
    ScriptQuery(script::Query),
    #[prost(message, tag = "40")]
    ScriptState(script::State),
    #[prost(message, tag = "41")]
    RestartPrepare(restart::Prepare),
    #[prost(message, tag = "42")]
    RestartChallenge(restart::Challenge),
    #[prost(message, tag = "43")]
    RestartDeliver(restart::Deliver),
    #[prost(message, tag = "44")]
    RestartProgress(restart::Progress),
    #[prost(message, tag = "45")]
    RestartCancel(restart::Cancel),
    #[prost(message, tag = "46")]
    PatchReport(patches::Report),
    #[prost(message, tag = "47")]
    PatchPrepare(patches::Prepare),
    #[prost(message, tag = "48")]
    PatchChallenge(patches::Challenge),
    #[prost(message, tag = "49")]
    PatchDeliver(patches::Deliver),
    #[prost(message, tag = "50")]
    PatchProgress(patches::Progress),
    #[prost(message, tag = "51")]
    PatchQuery(patches::Query),
    #[prost(message, tag = "52")]
    PackageAssignment(patches::Assignment),
    #[prost(message, tag = "53")]
    TerminalPrepare(terminal::Prepare),
    #[prost(message, tag = "54")]
    TerminalChallenge(terminal::Challenge),
    #[prost(message, tag = "55")]
    TerminalOpen(terminal::Open),
    #[prost(message, tag = "56")]
    TerminalOpened(terminal::Opened),
    #[prost(message, tag = "57")]
    TerminalInput(terminal::Data),
    #[prost(message, tag = "58")]
    TerminalOutput(terminal::Data),
    #[prost(message, tag = "59")]
    TerminalTaken(terminal::Taken),
    #[prost(message, tag = "60")]
    TerminalResize(terminal::Resize),
    #[prost(message, tag = "61")]
    TerminalClose(terminal::Close),
    #[prost(message, tag = "62")]
    TerminalEnded(terminal::Ended),
    #[prost(message, tag = "63")]
    DomainCheck(domain::Check),
    #[prost(message, tag = "64")]
    DomainChecked(domain::Checked),
    #[prost(message, tag = "65")]
    DomainUnits(domain::Units),
    #[prost(message, tag = "66")]
    DomainUnitsFound(domain::UnitsFound),
    #[prost(message, tag = "67")]
    DomainPrepare(domain::Prepare),
    #[prost(message, tag = "68")]
    DomainReady(domain::Ready),
    #[prost(message, tag = "69")]
    DomainProvision(domain::Provision),
    #[prost(message, tag = "70")]
    DomainProvisioned(domain::Provisioned),
    #[prost(message, tag = "71")]
    DomainApply(domain::Apply),
    #[prost(message, tag = "72")]
    DomainApplied(domain::Applied),
    #[prost(message, tag = "73")]
    DomainVerify(domain::Verify),
    #[prost(message, tag = "74")]
    DomainVerified(domain::Verified),
    #[prost(message, tag = "75")]
    AgentOffer(update::Offer),
    #[prost(message, tag = "76")]
    AgentReport(update::Report),
    #[prost(message, tag = "77")]
    RecordingOffer(recording::Offer),
    #[prost(message, tag = "78")]
    RecordingWant(recording::Want),
    #[prost(message, tag = "79")]
    RecordingPiece(recording::Piece),
    #[prost(message, tag = "80")]
    RecordingSettled(recording::Settled),
}

/// First message from the agent.
#[derive(Clone, PartialEq, Message)]
pub struct Hello {
    #[prost(uint32, tag = "1")]
    pub min_version: u32,
    #[prost(uint32, tag = "2")]
    pub max_version: u32,
    #[prost(string, tag = "3")]
    pub agent_version: String,
    #[prost(string, tag = "4")]
    pub platform: String,
    /// Features this agent build offers on its platform, such as `inventory` or `health.encryption`.
    #[prost(string, repeated, tag = "5")]
    pub capabilities: Vec<String>,
    /// Seconds since the operating system started; a value below the time since a restart was
    /// asked for proves that it happened.
    #[prost(uint64, optional, tag = "6")]
    pub uptime_seconds: Option<u64>,
    /// How the agent was installed, in the words of a release, such as `windows-x64-msi`.
    #[prost(string, tag = "7")]
    pub package: String,
}

pub const MAX_CAPABILITIES: usize = 32;
pub const MAX_CAPABILITY_BYTES: usize = 48;

/// Accepted handshake; `version` applies for the rest of the session.
#[derive(Clone, PartialEq, Message)]
pub struct Welcome {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(uint32, tag = "2")]
    pub keepalive_seconds: u32,
    #[prost(string, tag = "3")]
    pub server_version: String,
    #[prost(bytes = "vec", tag = "4")]
    pub connection_id: Vec<u8>,
    #[prost(message, optional, tag = "5")]
    pub remote: Option<remote::Context>,
    /// Whose grants start scripts on this connection; only for an agent that offers them.
    #[prost(message, optional, tag = "6")]
    pub scripts: Option<remote::Context>,
    /// Present when the agent offers restarts.
    #[prost(message, optional, tag = "7")]
    pub restarts: Option<remote::Context>,
    /// Present when the agent handles updates.
    #[prost(message, optional, tag = "8")]
    pub patches: Option<remote::Context>,
    /// Present when the agent offers a terminal.
    #[prost(message, optional, tag = "9")]
    pub terminal: Option<remote::Context>,
    /// Present when the agent offers files, processes and services.
    #[prost(message, optional, tag = "10")]
    pub tools: Option<remote::Context>,
    /// Present when the agent can take part in joining a domain.
    #[prost(message, optional, tag = "11")]
    pub domain: Option<remote::Context>,
}

/// Refused handshake; the server closes the connection after sending it.
#[derive(Clone, PartialEq, Message)]
pub struct Reject {
    #[prost(enumeration = "RejectReason", tag = "1")]
    pub reason: i32,
    #[prost(uint32, tag = "2")]
    pub min_version: u32,
    #[prost(uint32, tag = "3")]
    pub max_version: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, prost::Enumeration)]
#[repr(i32)]
pub enum RejectReason {
    Unspecified = 0,
    UnsupportedVersion = 1,
    InvalidHello = 2,
}

#[derive(Clone, PartialEq, Message)]
pub struct Ping {
    #[prost(uint64, tag = "1")]
    pub nonce: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Pong {
    #[prost(uint64, tag = "1")]
    pub nonce: u64,
}

/// Server to the tenant's designated directory connector: what it may read.
#[derive(Clone, PartialEq, Message)]
pub struct DirectoryAssignment {
    #[prost(uint64, tag = "1")]
    pub revision: u64,
    #[prost(string, tag = "2")]
    pub domain: String,
    /// Always `ldaps://`; plain LDAP is refused by the connector.
    #[prost(string, tag = "3")]
    pub url: String,
    /// Trust anchors for the directory; system roots are never used.
    #[prost(string, tag = "4")]
    pub ca_pem: String,
    /// Searches stay inside these organizational units.
    #[prost(string, repeated, tag = "5")]
    pub base_dns: Vec<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct DirectoryReport {
    #[prost(uint64, tag = "1")]
    pub revision: u64,
    #[prost(bool, tag = "2")]
    pub ok: bool,
    #[prost(uint32, tag = "3")]
    pub objects: u32,
    /// Stable error code such as `tls`, `bind` or `boundary`; never directory content.
    #[prost(string, tag = "4")]
    pub error: String,
    /// The scan whose `DirectoryChunk`s precede this report; zero when nothing was sent.
    #[prost(uint64, tag = "5")]
    pub scan: u64,
}

/// One computer object inside the directory boundary; no other attribute leaves the directory.
#[derive(Clone, PartialEq, Message)]
pub struct DirectoryComputer {
    /// The 16 bytes of `objectGUID` as the directory stores them.
    #[prost(bytes = "vec", tag = "1")]
    pub object_guid: Vec<u8>,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(string, tag = "3")]
    pub dns_host_name: String,
    #[prost(string, tag = "4")]
    pub distinguished_name: String,
    #[prost(string, tag = "5")]
    pub operating_system: String,
    #[prost(string, tag = "6")]
    pub operating_system_version: String,
    /// Unix seconds of `lastLogonTimestamp`; zero when unknown.
    #[prost(int64, tag = "7")]
    pub last_logon: i64,
    #[prost(bool, tag = "8")]
    pub disabled: bool,
}

/// Part of one directory scan; the `DirectoryReport` with the same `scan` closes it.
#[derive(Clone, PartialEq, Message)]
pub struct DirectoryChunk {
    #[prost(uint64, tag = "1")]
    pub revision: u64,
    #[prost(uint64, tag = "2")]
    pub scan: u64,
    #[prost(message, repeated, tag = "3")]
    pub computers: Vec<DirectoryComputer>,
}

pub const MAX_DIRECTORY_CHUNK: usize = 200;
/// Encoded size limit of one chunk, well below `MAX_MESSAGE_BYTES`.
pub const DIRECTORY_CHUNK_BYTES: usize = MAX_MESSAGE_BYTES / 2;
/// Text attribute limits; longer values are cut by the connector and refused by the server.
pub const MAX_DIRECTORY_TEXT: usize = 256;
pub const MAX_DIRECTORY_DN: usize = 512;

/// Most samples in one batch; the next batch waits for the acknowledgement.
pub const MAX_BATCH_SAMPLES: usize = 60;

/// One minute of device metrics; counters are deltas since the previous sample.
#[derive(Clone, PartialEq, Message)]
pub struct Sample {
    /// Unix time in seconds, aligned to the minute.
    #[prost(int64, tag = "1")]
    pub at: i64,
    #[prost(uint32, tag = "2")]
    pub cpu_permille: u32,
    #[prost(uint64, tag = "3")]
    pub memory_used: u64,
    #[prost(uint64, tag = "4")]
    pub memory_total: u64,
    #[prost(uint64, tag = "5")]
    pub disk_used: u64,
    #[prost(uint64, tag = "6")]
    pub disk_total: u64,
    #[prost(uint64, tag = "7")]
    pub net_rx: u64,
    #[prost(uint64, tag = "8")]
    pub net_tx: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct MetricsBatch {
    #[prost(uint64, tag = "1")]
    pub sequence: u64,
    #[prost(message, repeated, tag = "2")]
    pub samples: Vec<Sample>,
    /// Samples the agent discarded because its buffer was full.
    #[prost(uint64, tag = "3")]
    pub dropped: u64,
}

/// Sent after the batch is stored; only then may the agent forget it.
#[derive(Clone, PartialEq, Message)]
pub struct MetricsAck {
    #[prost(uint64, tag = "1")]
    pub sequence: u64,
}

/// Items per inventory chunk; keeps every chunk well below the message limit.
pub const MAX_INVENTORY_ITEMS: usize = 200;
pub const MAX_INVENTORY_TEXT: usize = 256;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Message)]
pub struct InventoryKey {
    /// `hardware`, `os`, `disk`, `software` or `admin`.
    #[prost(string, tag = "1")]
    pub kind: String,
    #[prost(string, tag = "2")]
    pub key: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct InventoryItem {
    #[prost(message, optional, tag = "1")]
    pub key: Option<InventoryKey>,
    #[prost(string, tag = "2")]
    pub value: String,
}

/// One chunk of a full reconciliation or of a change set.
#[derive(Clone, PartialEq, Message)]
pub struct InventoryUpdate {
    #[prost(uint64, tag = "1")]
    pub sequence: u64,
    /// A full reconciliation starts a new generation; changes carry the current one.
    #[prost(uint64, tag = "2")]
    pub generation: u64,
    #[prost(bool, tag = "3")]
    pub full: bool,
    /// Set on the final chunk; a full reconciliation then removes everything not resent.
    #[prost(bool, tag = "4")]
    pub last: bool,
    #[prost(message, repeated, tag = "5")]
    pub upserts: Vec<InventoryItem>,
    #[prost(message, repeated, tag = "6")]
    pub removals: Vec<InventoryKey>,
}

#[derive(Clone, PartialEq, Message)]
pub struct InventoryAck {
    #[prost(uint64, tag = "1")]
    pub sequence: u64,
    /// False when a change set did not match the stored generation; the agent then reconciles fully.
    #[prost(bool, tag = "2")]
    pub applied: bool,
}

pub const MAX_HEALTH_CHECKS: usize = 16;
pub const MAX_HEALTH_SUBJECTS: usize = 16;
/// Characters in a summary or subject.
pub const MAX_HEALTH_TEXT: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, prost::Enumeration)]
#[repr(i32)]
pub enum HealthState {
    Unspecified = 0,
    Ok = 1,
    Warning = 2,
    Critical = 3,
    /// The check cannot run here: not on this platform, edition or with these rights.
    Unavailable = 4,
}

#[derive(Clone, PartialEq, Message)]
pub struct HealthCheck {
    /// `services`, `updates`, `antivirus`, `encryption` or `storage`.
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(enumeration = "HealthState", tag = "2")]
    pub state: i32,
    /// Stable reason such as `stopped`, `reboot_pending` or `access_denied`; the panel translates it.
    #[prost(string, tag = "3")]
    pub code: String,
    /// English fallback text for logs and older panels.
    #[prost(string, tag = "4")]
    pub summary: String,
    /// What the reason refers to: service names, volumes, disks or a day count.
    #[prost(string, repeated, tag = "5")]
    pub subjects: Vec<String>,
}

/// The latest result of every check; each report replaces the previous one.
#[derive(Clone, PartialEq, Message)]
pub struct HealthReport {
    #[prost(uint64, tag = "1")]
    pub sequence: u64,
    #[prost(message, repeated, tag = "2")]
    pub checks: Vec<HealthCheck>,
}

#[derive(Clone, PartialEq, Message)]
pub struct HealthAck {
    #[prost(uint64, tag = "1")]
    pub sequence: u64,
}

pub const MAX_POLICY_SETTINGS: usize = 64;

#[derive(Clone, PartialEq, Message)]
pub struct PolicySetting {
    /// Such as `health.low_space_percent`; agents ignore keys they do not know.
    #[prost(string, tag = "1")]
    pub key: String,
    #[prost(int64, tag = "2")]
    pub value: i64,
}

/// The device's effective settings after inheritance; it replaces any earlier assignment.
#[derive(Clone, PartialEq, Message)]
pub struct PolicyAssignment {
    #[prost(message, repeated, tag = "1")]
    pub settings: Vec<PolicySetting>,
}

/// An operator asked for current data: the agent runs its health checks and collects its inventory at once.
#[derive(Clone, PartialEq, Message)]
pub struct RefreshRequest {}

#[derive(Debug)]
pub enum DecodeError {
    TooLarge,
    Malformed(prost::DecodeError),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge => f.write_str("protocol message exceeds the size limit"),
            Self::Malformed(error) => write!(f, "malformed protocol message: {error}"),
        }
    }
}

impl std::error::Error for DecodeError {}

pub fn encode(body: Body) -> Vec<u8> {
    Envelope { body: Some(body) }.encode_to_vec()
}

/// `Ok(None)` is a message type from a newer peer that this build does not know.
pub fn decode(bytes: &[u8]) -> Result<Option<Body>, DecodeError> {
    if bytes.len() > MAX_MESSAGE_BYTES {
        return Err(DecodeError::TooLarge);
    }
    Envelope::decode(bytes)
        .map(|envelope| envelope.body)
        .map_err(DecodeError::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(min: u32, max: u32) -> VersionRange {
        VersionRange::new(min, max).unwrap()
    }

    #[test]
    fn negotiation_picks_the_highest_common_version() {
        assert_eq!(range(1, 2).negotiate(range(1, 1)), Some(1));
        assert_eq!(range(1, 2).negotiate(range(2, 3)), Some(2));
        assert_eq!(range(2, 4).negotiate(range(1, 3)), Some(3));
        assert_eq!(range(2, 2).negotiate(range(1, 1)), None);
        assert_eq!(range(1, 1).negotiate(range(3, 5)), None);
    }

    #[test]
    fn invalid_ranges_are_refused() {
        assert_eq!(VersionRange::new(0, 1), None);
        assert_eq!(VersionRange::new(3, 2), None);
        assert!(range(1, 3).contains(2) && !range(1, 3).contains(4));
    }

    #[test]
    fn messages_round_trip() {
        let hello = Body::Hello(Hello {
            min_version: 1,
            max_version: 2,
            agent_version: "0.1.0".into(),
            platform: "windows".into(),
            capabilities: vec!["inventory".into()],
            uptime_seconds: Some(90),
            package: "windows-x64-msi".into(),
        });
        assert_eq!(decode(&encode(hello.clone())).unwrap(), Some(hello));
        let reject = Body::Reject(Reject {
            reason: RejectReason::UnsupportedVersion as i32,
            min_version: 2,
            max_version: 3,
        });
        assert_eq!(decode(&encode(reject.clone())).unwrap(), Some(reject));
    }

    #[derive(Clone, PartialEq, Message)]
    struct NewerHello {
        #[prost(uint32, tag = "1")]
        min_version: u32,
        #[prost(uint32, tag = "2")]
        max_version: u32,
        #[prost(string, tag = "3")]
        agent_version: String,
        #[prost(string, tag = "4")]
        platform: String,
        #[prost(string, repeated, tag = "9")]
        capabilities: Vec<String>,
    }

    #[derive(Clone, PartialEq, Message)]
    struct NewerEnvelope {
        #[prost(message, optional, tag = "1")]
        hello: Option<NewerHello>,
        #[prost(message, optional, tag = "1000")]
        notice: Option<Ping>,
    }

    #[test]
    fn newer_fields_and_message_types_are_tolerated() {
        let hello = NewerEnvelope {
            hello: Some(NewerHello {
                min_version: 1,
                max_version: 3,
                agent_version: "0.2.0".into(),
                platform: "linux".into(),
                capabilities: vec!["inventory".into()],
            }),
            notice: None,
        };
        let Some(Body::Hello(decoded)) = decode(&hello.encode_to_vec()).unwrap() else {
            panic!("hello was not decoded");
        };
        assert_eq!(
            (decoded.max_version, decoded.platform.as_str()),
            (3, "linux")
        );
        let unknown = NewerEnvelope {
            hello: None,
            notice: Some(Ping { nonce: 7 }),
        };
        assert_eq!(decode(&unknown.encode_to_vec()).unwrap(), None);
    }

    #[test]
    fn oversized_and_malformed_input_is_rejected() {
        assert!(matches!(
            decode(&vec![0; MAX_MESSAGE_BYTES + 1]),
            Err(DecodeError::TooLarge)
        ));
        assert!(matches!(
            decode(&[0x0a, 0xff]),
            Err(DecodeError::Malformed(_))
        ));
    }
}
