use super::*;

/// One attachment to download and decrypt for display.
#[derive(Clone, Debug)]
pub struct DownloadItem {
    pub message_id: Uuid,
    pub url: String,
    pub key: [u8; 32],
    pub nonce: [u8; 12],
}

/// Outcome of blocking credential-store work done on the worker pool.
#[derive(Debug)]
pub enum PersistResult {
    Loaded(Box<Result<Option<StoredDevice>, String>>),
    Saved(Result<(), String>),
}

/// A Skip held back for a moment so it can be undone. Decisions cannot be
/// changed once the server has them, so the request waits until the window
/// closes, the next decision is made, or the tab changes.
#[derive(Clone, Debug)]
pub struct PendingSkip {
    pub card: EncounterCard,
    pub remaining: f64,
}

pub(super) type MediaBatch = (Vec<DownloadItem>, Vec<Result<ApiResponse, String>>);

pub(super) fn default_credentials() -> Credentials {
    #[cfg(test)]
    {
        // Tests never touch the real OS keychain.
        Credentials::memory()
    }
    #[cfg(not(test))]
    {
        Credentials::system()
    }
}

/// 32 random bytes from the OS RNG, for the pickle key.
pub(super) fn random_pickle_key() -> [u8; 32] {
    crate::crypto::os_random()
}

/// Canonical device-approval statement. Must match
/// `chummatag_contracts::device_approval_message` on the server.
pub(super) fn device_approval_message(
    user_id: Uuid,
    device_id: Uuid,
    identity_key: &str,
) -> String {
    format!("chummatag-device-approval:v1:{user_id}:{device_id}:{identity_key}")
}

/// Canonical approval-PIN statement. Must match
/// `chummatag_contracts::approval_pin_message` on the server.
pub(super) fn approval_pin_message(user_id: Uuid, device_id: Uuid, new_pin: &str) -> String {
    format!("chummatag-approval-pin:v1:{user_id}:{device_id}:{new_pin}")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Discover,
    Matches,
    Chats,
    Profile,
}

impl Tab {
    pub fn label(&self) -> &'static str {
        match self {
            Tab::Discover => "Discover",
            Tab::Matches => "Tags",
            Tab::Chats => "Chats",
            Tab::Profile => "Profile",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Phone,
    Otp,
    /// Waiting for the profile service's onboarding flags before routing.
    Checking,
    Birthdate,
    ProfileSetup,
    Interests,
    Preferences,
    Emergency,
    SecurityCenter,
    Report,
    ThemeStudio,
    Main,
}

#[derive(Clone, Debug, Default)]
pub struct Session {
    pub user: UserSummary,
    pub tokens: Tokens,
}

/// What to do with a batch of responses (also tags the request).
#[derive(Clone, Debug)]
pub enum Action {
    RequestOtp,
    VerifyOtp,
    /// Merge the profile service's onboarding flags after sign-in.
    ReconcileOnboarding,
    SetBirthdate,
    SaveProfile,
    LoadInterests,
    SaveInterests,
    SavePreferences,
    UpdateAgeRange,
    /// Save the discovery visibility switch from the Profile tab.
    UpdateDiscoverable,
    /// Upload a picked avatar image (base64 body built when sending).
    UploadAvatar,
    StartSession,
    StopSession,
    LoadCards,
    Decide {
        pair_id: Uuid,
        tag: bool,
    },
    LoadMatches,
    Unmatch {
        match_id: Uuid,
        peer_id: Uuid,
    },
    BlockUser {
        peer_id: Uuid,
    },
    LoadConversations,
    LoadConversationForPeer {
        peer_id: Uuid,
    },
    OpenConversation {
        id: Uuid,
        peer: Uuid,
        claim_bundle: bool,
    },
    SendMessage {
        conversation_id: Uuid,
        plaintext: String,
    },
    UploadAttachment {
        conversation_id: Uuid,
        key: [u8; 32],
        nonce: [u8; 12],
        mime: String,
        name: String,
    },
    MarkRead {
        conversation_id: Uuid,
        message_id: Uuid,
    },
    LoadProfileTab,
    UpdateSafety {
        require_mutual: Option<bool>,
        paused: Option<bool>,
    },
    UpdateNotifications {
        matches: Option<bool>,
        messages: Option<bool>,
        safety: Option<bool>,
        social: Option<bool>,
    },
    Unblock {
        user_id: Uuid,
    },
    /// Approve another device of this account (signed by this device).
    ApproveDevice {
        device_id: Uuid,
    },
    /// Set or change the account's approval PIN.
    SetApprovalPin,
    /// Approve a pending device with the approval PIN.
    ApproveWithPin {
        device_id: Uuid,
    },
    /// Start a safety check-in for a chat.
    StartCheckIn {
        conversation_id: Uuid,
    },
    /// Close a check-in as safe or cancelled.
    ResolveCheckIn {
        id: Uuid,
    },
    /// Add a trusted contact from the Security Centre fields.
    AddTrustedContact,
    /// Remove one trusted contact.
    RemoveTrustedContact {
        id: Uuid,
    },
    /// File a report about the peer of an open conversation.
    ReportUser {
        peer_id: Uuid,
        conversation_id: Uuid,
    },
    /// Save edited profile details from the Profile tab.
    UpdateProfileDetails,
    Logout,
    DeleteAccount,
}
