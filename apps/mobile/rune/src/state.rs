//! Application state, background request plumbing and response handling.
//!
//! Network calls run on Rune's worker pool through [`Latest`]: a screen queues
//! calls with [`State::request`], the worker executes them, and [`poll`]
//! applies the result on the UI thread.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use base64::Engine;
use rune::credentials::Credentials;
use rune::{Image, ImageCache, Latest, TextEdit, Tx, Waker};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::{
    execute_batch, ApiResponse, PendingCall, RequestContext, Tokens, DEFAULT_API_BASE,
};
use crate::crypto::DeviceCrypto;
use crate::models::*;
use crate::storage::{self, StoredDevice};

/// How many one-time keys are published per device registration.
const ONE_TIME_KEYS_PER_UPLOAD: usize = 10;

/// Below this many server-side one-time keys, top up again.
const ONE_TIME_KEYS_LOW_WATER: i64 = 20;

/// Bound on the persisted plaintext cache (oldest messages are evicted).
const MAX_CACHED_PLAINTEXTS: usize = 500;

/// Same limit the chat service enforces on attachments.
const MAX_ATTACHMENT_BYTES: usize = 5 * 1024 * 1024;

/// How long a skipped card stays undoable before its decision is sent.
const UNDO_WINDOW_SECONDS: f64 = 5.0;

/// Past this horizontal travel (points), releasing a dragged card decides it.
pub const SWIPE_COMMIT_POINTS: f32 = 64.0;

/// Serializes credential-store writes and drops stale ones: a slow older save
/// must never overwrite the newer state that finished first.
static SAVE_LOCK: Mutex<()> = Mutex::new(());
static SAVE_LATEST: AtomicU64 = AtomicU64::new(0);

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

type MediaBatch = (Vec<DownloadItem>, Vec<Result<ApiResponse, String>>);

fn default_credentials() -> Credentials {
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
fn random_pickle_key() -> [u8; 32] {
    crate::crypto::os_random()
}

/// Canonical device-approval statement. Must match
/// `chummatag_contracts::device_approval_message` on the server.
fn device_approval_message(user_id: Uuid, device_id: Uuid, identity_key: &str) -> String {
    format!("chummatag-device-approval:v1:{user_id}:{device_id}:{identity_key}")
}

/// Canonical approval-PIN statement. Must match
/// `chummatag_contracts::approval_pin_message` on the server.
fn approval_pin_message(user_id: Uuid, device_id: Uuid, new_pin: &str) -> String {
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
    Birthdate,
    ProfileSetup,
    Interests,
    Emergency,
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
    SetBirthdate,
    SaveProfile,
    LoadInterests,
    SaveInterests,
    UpdateAgeRange,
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
    Logout,
    DeleteAccount,
}

pub struct State {
    pub base_url: TextEdit,
    pub screen: Screen,
    pub tab: Tab,
    pub session: Option<Session>,
    pub onboarding: Onboarding,
    pub latest: Latest<(Action, Vec<Result<ApiResponse, String>>)>,
    /// Device registration runs in its own slot so it never competes with a
    /// screen's request for the single `latest` slot.
    pub registration: Latest<Vec<Result<ApiResponse, String>>>,
    /// Platform credential store and the slot that runs its blocking I/O.
    pub credentials: Credentials,
    pub persistence: Latest<PersistResult>,
    /// Attachment downloads (blocking media fetches) run in their own slot.
    pub media: Latest<MediaBatch>,
    pub image_waker: Option<Waker>,
    pub image_cache: Option<ImageCache>,
    /// Message id -> decoded attachment image, ready to draw.
    pub attachment_images: HashMap<Uuid, Image>,
    pub busy: bool,
    pub error: Option<String>,
    pub flash: Option<String>,
    /// Light/dark override picked in Profile; `None` follows the system.
    pub dark_override: Option<bool>,
    /// True when this device is waiting for another device's approval.
    pub device_pending: bool,
    /// All devices of the signed-in account (including pending ones).
    pub my_devices: Vec<DeviceView>,
    /// Whether the account has an approval PIN set.
    pub pin_set: bool,
    /// Field for setting or changing the approval PIN.
    pub pin_new: TextEdit,
    /// Field for approving this pending device with the PIN.
    pub pin_approve: TextEdit,

    // End-to-end encryption (device-local state; private keys never leave).
    pub crypto: DeviceCrypto,
    pub device_id: Option<Uuid>,
    pub device_registered: bool,
    /// Last count of unclaimed one-time keys the server reported.
    pub one_time_keys_available: Option<i64>,
    /// Whether keys were already topped up in this launch.
    pub keys_replenished: bool,
    /// Key the device state is pickled with before it is stored.
    pub pickle_key: Option<[u8; 32]>,
    /// True once the stored identity has been read (or found absent).
    pub keys_loaded: bool,
    /// Account the stored identity belongs to, to detect a different sign-in.
    pub persisted_user: Option<Uuid>,
    /// Message id -> plaintext we already know (decrypted once, or sent by us).
    /// Olm message keys are single-use, so a message is never decrypted twice.
    pub plaintexts: HashMap<Uuid, String>,
    /// Device id -> public identity key, for every peer device we learned of
    /// (including revoked ones, so old messages stay attributable).
    pub device_identities: HashMap<Uuid, String>,
    /// Peer user id -> the device ids currently active for them.
    pub peer_devices: HashMap<Uuid, Vec<Uuid>>,
    /// Peer user id -> the device ids the user already approved.
    pub approved_devices: HashMap<Uuid, Vec<Uuid>>,
    /// Peers whose active device set changed since approval: sending is
    /// paused until the user reviews the new devices.
    pub device_changes: HashMap<Uuid, Vec<Uuid>>,
    /// Identity keys the user marked as verified out of band.
    pub verified: HashSet<String>,
    /// Peer user id -> last verified transparency checkpoint (seq, head).
    pub transparency: Vec<(Uuid, i64, String)>,
    /// Whether the safety-number panel is open in the conversation.
    pub show_safety: bool,
    /// Passphrase for exporting or restoring the encrypted identity backup.
    pub backup_passphrase: TextEdit,

    // Local app lock (prototype: passcode lock).
    pub passcode: Option<String>,
    pub passcode_input: TextEdit,
    pub passcode_confirm: TextEdit,
    pub setting_passcode: bool,
    pub locked: bool,
    pub lock_error: Option<String>,

    // Chat UX (prototype: options, plan, safety check-in).
    pub show_chat_options: bool,
    pub plan_time: TextEdit,
    pub plan_place: TextEdit,
    pub composing_plan: bool,
    /// Active safety check-ins by conversation id (label like "10:30 pm").
    pub checkins: HashMap<Uuid, String>,

    // Sign-in / onboarding forms.
    pub phone: TextEdit,
    pub otp: TextEdit,
    pub birthdate: TextEdit,
    pub display_name: TextEdit,
    pub bio: TextEdit,
    pub age_min: TextEdit,
    pub age_max: TextEdit,
    /// Whether the age-range editor is open on Discover.
    pub editing_age: bool,

    // Data.
    pub interests_catalog: Vec<Interest>,
    pub selected_interests: Vec<String>,
    pub discovering: bool,
    pub cards: Vec<EncounterCard>,
    /// The last skipped card while it is still undoable.
    pub pending_skip: Option<PendingSkip>,
    /// Horizontal offset of the encounter card while it is dragged (points).
    pub swipe_x: f32,
    pub matches: Vec<MatchSummary>,
    pub conversations: Vec<ConversationSummary>,
    pub open_conversation: Option<Uuid>,
    pub messages: Vec<Message>,
    pub message: TextEdit,
    pub profile: Option<MyProfileResponse>,
    pub safety: Option<SafetySettings>,
    pub notification_prefs: Option<NotificationPreferences>,
    pub blocked: Vec<BlockedUser>,
    pub restrictions: Vec<RestrictionView>,
    pub confirm_delete: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            base_url: TextEdit::new(DEFAULT_API_BASE),
            screen: Screen::Phone,
            tab: Tab::Discover,
            session: None,
            onboarding: Onboarding::default(),
            latest: Latest::default(),
            registration: Latest::default(),
            credentials: default_credentials(),
            persistence: Latest::default(),
            media: Latest::default(),
            image_waker: None,
            image_cache: None,
            attachment_images: HashMap::new(),
            busy: false,
            error: None,
            flash: None,
            dark_override: None,
            device_pending: false,
            my_devices: Vec::new(),
            pin_set: false,
            pin_new: TextEdit::new(""),
            pin_approve: TextEdit::new(""),
            crypto: DeviceCrypto::new(),
            device_id: None,
            device_registered: false,
            one_time_keys_available: None,
            keys_replenished: false,
            pickle_key: None,
            keys_loaded: false,
            persisted_user: None,
            plaintexts: HashMap::new(),
            device_identities: HashMap::new(),
            peer_devices: HashMap::new(),
            approved_devices: HashMap::new(),
            device_changes: HashMap::new(),
            verified: HashSet::new(),
            transparency: Vec::new(),
            show_safety: false,
            backup_passphrase: TextEdit::new(""),
            passcode: None,
            passcode_input: TextEdit::new(""),
            passcode_confirm: TextEdit::new(""),
            setting_passcode: false,
            locked: false,
            lock_error: None,
            show_chat_options: false,
            plan_time: TextEdit::new(""),
            plan_place: TextEdit::new(""),
            composing_plan: false,
            checkins: HashMap::new(),
            phone: TextEdit::new(""),
            otp: TextEdit::new(""),
            birthdate: TextEdit::new(""),
            display_name: TextEdit::new(""),
            bio: TextEdit::new(""),
            age_min: TextEdit::new("18"),
            age_max: TextEdit::new("99"),
            editing_age: false,
            interests_catalog: Vec::new(),
            selected_interests: Vec::new(),
            discovering: false,
            cards: Vec::new(),
            pending_skip: None,
            swipe_x: 0.0,
            matches: Vec::new(),
            conversations: Vec::new(),
            open_conversation: None,
            messages: Vec::new(),
            message: TextEdit::new(""),
            profile: None,
            safety: None,
            notification_prefs: None,
            blocked: Vec::new(),
            restrictions: Vec::new(),
            confirm_delete: false,
        }
    }
}

impl State {
    pub fn my_id(&self) -> Option<Uuid> {
        self.session.as_ref().map(|session| session.user.id)
    }

    pub fn me(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// Queue a batch of API calls; [`poll`] applies the responses.
    pub fn request(&mut self, action: Action, calls: Vec<PendingCall>) {
        if calls.is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        let context = self.context(calls);
        self.latest.request(action.clone(), move |action| {
            (action, execute_batch(context))
        });
    }

    fn context(&self, calls: Vec<PendingCall>) -> RequestContext {
        RequestContext {
            base_url: self.base_url.text.trim().to_string(),
            access_token: self.session.as_ref().map(|s| s.tokens.access_token.clone()),
            refresh_token: self
                .session
                .as_ref()
                .map(|s| s.tokens.refresh_token.clone()),
            calls,
        }
    }

    /// Publish this device's identity key and top up its one-time keys.
    ///
    /// Runs once per launch, and again whenever the server-reported supply is
    /// low, in its own background slot so a screen request never cancels it.
    pub fn register_device(&mut self) {
        if !self.keys_loaded || self.session.is_none() {
            return;
        }
        if self.keys_replenished
            && self
                .one_time_keys_available
                .is_some_and(|available| available >= ONE_TIME_KEYS_LOW_WATER)
        {
            return;
        }
        // No stored identity was adopted (first run, or it belonged to another
        // account): create the key now so registration can be persisted.
        if self.pickle_key.is_none() {
            self.pickle_key = Some(random_pickle_key());
        }
        let device_id = self.device_id.unwrap_or_else(Uuid::new_v4);
        self.device_id = Some(device_id);
        let identity_key = self.crypto.identity_key();
        let one_time_keys: Vec<Value> = self
            .crypto
            .generate_one_time_keys(ONE_TIME_KEYS_PER_UPLOAD)
            .into_iter()
            .map(|key| json!({ "key_id": key.key_id, "public_key": key.public_key }))
            .collect();
        let context = self.context(vec![PendingCall::post(
            "/v1/chat/devices",
            json!({
                "device_id": device_id,
                "identity_key": identity_key,
                "signing_key": self.crypto.signing_key(),
                "one_time_keys": one_time_keys,
            }),
        )]);
        self.registration
            .request((), move |_| execute_batch(context));
    }

    /// Approve another device of this account: sign its canonical statement
    /// with this device's key and ask the server to activate it. Only an
    /// approved device can do this; the server verifies the signature.
    pub fn approve_device(&mut self, device_id: Uuid) {
        let (Some(me), Some(my_device)) = (self.my_id(), self.device_id) else {
            return;
        };
        let Some(target) = self
            .my_devices
            .iter()
            .find(|device| device.device_id == device_id)
        else {
            return;
        };
        let message = device_approval_message(me, device_id, &target.identity_key);
        let signature = self.crypto.sign(message.as_bytes());
        self.request(
            Action::ApproveDevice { device_id },
            vec![
                PendingCall::post(
                    format!("/v1/chat/devices/{device_id}/approve"),
                    json!({
                        "approver_device_id": my_device,
                        "signature": signature,
                    }),
                ),
                PendingCall::get(format!("/v1/chat/users/{me}/devices")),
            ],
        );
    }

    /// Set or change the approval PIN. When a PIN already exists and this
    /// device is approved, the signature path is not needed.
    pub fn set_approval_pin(&mut self) {
        let pin = self.pin_new.text.trim().to_string();
        if pin.len() < 6 || pin.len() > 12 || !pin.chars().all(|c| c.is_ascii_digit()) {
            self.error = Some("Use a 6-12 digit PIN.".into());
            return;
        }
        let (Some(me), Some(device)) = (self.my_id(), self.device_id) else {
            return;
        };
        let message = approval_pin_message(me, device, &pin);
        let signature = self.crypto.sign(message.as_bytes());
        self.request(
            Action::SetApprovalPin,
            vec![PendingCall::put(
                "/v1/chat/approval-pin",
                json!({
                    "device_id": device,
                    "signature": signature,
                    "new_pin": pin,
                }),
            )],
        );
    }

    /// Approve this pending device with the account's approval PIN.
    pub fn approve_device_with_pin(&mut self, device_id: Uuid) {
        let pin = self.pin_approve.text.trim().to_string();
        if pin.is_empty() {
            self.error = Some("Enter your approval PIN.".into());
            return;
        }
        let Some(me) = self.my_id() else {
            return;
        };
        self.request(
            Action::ApproveWithPin { device_id },
            vec![
                PendingCall::post(
                    format!("/v1/chat/devices/{device_id}/approve-with-pin"),
                    json!({ "pin": pin }),
                ),
                PendingCall::get(format!("/v1/chat/users/{me}/devices")),
            ],
        );
    }

    pub fn lock_now(&mut self) {
        if self.passcode.is_some() {
            self.locked = true;
            self.passcode_input = TextEdit::new("");
            self.lock_error = None;
        }
    }

    pub fn begin_passcode_setup(&mut self) {
        self.setting_passcode = true;
        self.passcode_input = TextEdit::new("");
        self.passcode_confirm = TextEdit::new("");
        self.lock_error = None;
    }

    pub fn cancel_passcode_setup(&mut self) {
        self.setting_passcode = false;
        self.passcode_input = TextEdit::new("");
        self.passcode_confirm = TextEdit::new("");
        self.lock_error = None;
    }

    pub fn save_passcode(&mut self) {
        let a = self.passcode_input.text.trim().to_string();
        let b = self.passcode_confirm.text.trim().to_string();
        if a.len() < 4 {
            self.lock_error = Some("Use at least 4 digits.".into());
            return;
        }
        if a != b {
            self.lock_error = Some("Those did not match. Try again.".into());
            return;
        }
        self.passcode = Some(a);
        self.setting_passcode = false;
        self.locked = false;
        self.passcode_input = TextEdit::new("");
        self.passcode_confirm = TextEdit::new("");
        self.lock_error = None;
        self.flash = Some("Passcode set. Lock the app when you need privacy.".into());
    }

    pub fn remove_passcode(&mut self) {
        self.passcode = None;
        self.locked = false;
        self.setting_passcode = false;
        self.passcode_input = TextEdit::new("");
        self.passcode_confirm = TextEdit::new("");
        self.lock_error = None;
        self.flash = Some("Passcode removed.".into());
    }

    pub fn unlock_with_passcode(&mut self) {
        let entered = self.passcode_input.text.trim().to_string();
        if Some(entered.as_str()) == self.passcode.as_deref() {
            self.locked = false;
            self.passcode_input = TextEdit::new("");
            self.lock_error = None;
        } else {
            self.lock_error = Some("Wrong passcode. Try again.".into());
            self.passcode_input = TextEdit::new("");
        }
    }

    pub fn open_plan(&mut self) {
        self.composing_plan = true;
        self.plan_time = TextEdit::new("");
        self.plan_place = TextEdit::new("");
        self.show_chat_options = false;
    }

    pub fn cancel_plan(&mut self) {
        self.composing_plan = false;
    }

    pub fn send_plan(&mut self, conversation_id: Uuid) {
        let when = self.plan_time.text.trim().to_string();
        let place = self.plan_place.text.trim().to_string();
        if when.is_empty() || place.is_empty() {
            self.flash = Some("Pick a time and a place.".into());
            return;
        }
        let body = format!("Plan: {when} · {place} (proposed)");
        self.message = TextEdit::new(body);
        self.composing_plan = false;
        self.send_current_message(conversation_id);
    }

    pub fn set_checkin(&mut self, conversation_id: Uuid) {
        // Simple local check-in: 30 minutes from now label (static for now).
        self.checkins.insert(conversation_id, "30 minutes".into());
        self.show_chat_options = false;
        let trust = self
            .safety
            .as_ref()
            .map(|s| s.require_mutual_interests)
            .unwrap_or(false);
        let _ = trust; // trust setting is unrelated; keep message clear.
        self.flash = Some("Safety check-in set. Confirm you're safe when you're done.".into());
    }

    pub fn clear_checkin(&mut self, conversation_id: Uuid) {
        self.checkins.remove(&conversation_id);
        self.flash = Some("Check-in cleared. You're marked safe.".into());
    }

    /// Send the current message text (used by normal send and plan).
    pub fn send_current_message(&mut self, conversation_id: Uuid) {
        let body = self.message.text.trim().to_string();
        if body.is_empty() {
            return;
        }
        if self.device_pending {
            self.flash = Some("This device is waiting for approval before it can send.".into());
            return;
        }
        if !self.device_registered {
            self.flash = Some("Setting up secure messaging. Try again in a moment.".into());
            return;
        }
        let envelopes = match self.encrypt_for_conversation(conversation_id, &body) {
            Ok(envelopes) => envelopes,
            Err(err) => {
                self.flash = Some(err);
                return;
            }
        };
        self.message = TextEdit::new("");
        self.request(
            Action::SendMessage {
                conversation_id,
                plaintext: body,
            },
            vec![PendingCall::post(
                format!("/v1/chat/conversations/{conversation_id}/messages"),
                json!({
                    "kind": "text",
                    "device_id": self.device_id,
                    "envelopes": envelopes,
                }),
            )],
        );
    }

    /// Read the persisted device identity from the credential store in the
    /// background; `poll` applies it.
    pub fn load_device(&mut self) {
        let credentials = self.credentials.clone();
        self.persistence.request((), move |_| {
            PersistResult::Loaded(Box::new(storage::load(&credentials)))
        });
    }

    /// Persist the identity, sessions and peer keys in the background. Cheap
    /// to call often: pending saves are superseded by newer ones.
    pub fn save_device(&mut self) {
        let Some(stored) = self.stored_device() else {
            return;
        };
        let sequence = SAVE_LATEST.fetch_add(1, Ordering::SeqCst) + 1;
        let credentials = self.credentials.clone();
        self.persistence.request(sequence, move |sequence| {
            let _guard = SAVE_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if sequence < SAVE_LATEST.load(Ordering::SeqCst) {
                // A newer save is queued; writing this state would undo it.
                return PersistResult::Saved(Ok(()));
            }
            PersistResult::Saved(storage::save(&credentials, &stored))
        });
    }

    /// Snapshot of the in-memory identity as it is persisted, or None until a
    /// device id and pickle key exist.
    pub(crate) fn stored_device(&self) -> Option<StoredDevice> {
        let (Some(pickle_key), Some(device_id)) = (self.pickle_key, self.device_id) else {
            return None;
        };
        Some(StoredDevice {
            device_id,
            registered: self.device_registered,
            pickle_key,
            crypto: self.crypto.to_pickle(&pickle_key),
            device_identities: self
                .device_identities
                .iter()
                .map(|(device, identity)| (*device, identity.clone()))
                .collect(),
            peer_devices: self
                .peer_devices
                .iter()
                .map(|(peer, devices)| (*peer, devices.clone()))
                .collect(),
            approved_devices: self
                .approved_devices
                .iter()
                .map(|(peer, devices)| (*peer, devices.clone()))
                .collect(),
            user_id: self.my_id(),
            verified: self.verified.iter().cloned().collect(),
            one_time_keys_available: self.one_time_keys_available,
            plaintexts: self
                .plaintexts
                .iter()
                .map(|(message_id, text)| (*message_id, text.clone()))
                .collect(),
            transparency: self.transparency.clone(),
        })
    }

    /// True when `user_id` is a stored identity of a different signed-in
    /// account (or has no owner recorded), so it must never be reused here.
    fn belongs_to_other_account(&self, user_id: Option<Uuid>) -> bool {
        match (user_id, self.my_id()) {
            (Some(stored), Some(current)) => stored != current,
            // An identity with no recorded owner cannot be proven ours.
            (None, _) => true,
            // Not signed in yet: keep it for the sign-in that follows.
            (Some(_), None) => false,
        }
    }

    /// Adopt a stored identity: restore the Olm account, device id, peer-key
    /// maps and verification state. Refuses an identity that belongs to a
    /// different account, and never partially restores one it cannot decrypt.
    pub(crate) fn adopt_device(&mut self, stored: StoredDevice) -> Result<(), String> {
        if self.belongs_to_other_account(stored.user_id) {
            return Err("This encryption identity belongs to a different account.".to_string());
        }
        let crypto = DeviceCrypto::from_pickle(&stored.pickle_key, &stored.crypto)?;
        self.crypto = crypto;
        self.pickle_key = Some(stored.pickle_key);
        self.device_id = Some(stored.device_id);
        self.device_registered = stored.registered;
        self.persisted_user = stored.user_id;
        self.device_identities = stored.device_identities.into_iter().collect();
        self.peer_devices = stored.peer_devices.into_iter().collect();
        self.approved_devices = stored.approved_devices.into_iter().collect();
        self.one_time_keys_available = stored.one_time_keys_available;
        self.verified = stored.verified.into_iter().collect();
        self.transparency = stored.transparency;
        self.plaintexts = stored.plaintexts.into_iter().collect();
        self.keys_loaded = true;
        if self.session.is_some() {
            self.register_device();
        }
        Ok(())
    }

    /// Forget the current identity (used when a different account signs in on
    /// this device). The next registration overwrites the stored one.
    fn reset_device_identity(&mut self) {
        self.crypto = DeviceCrypto::new();
        self.device_id = None;
        self.device_registered = false;
        self.pickle_key = Some(random_pickle_key());
        self.device_identities.clear();
        self.peer_devices.clear();
        self.approved_devices.clear();
        self.device_changes.clear();
        self.one_time_keys_available = None;
        self.keys_replenished = false;
        self.plaintexts.clear();
        self.attachment_images.clear();
        self.verified.clear();
        self.transparency.clear();
        self.show_safety = false;
        self.device_pending = false;
        self.my_devices.clear();
    }

    /// Encrypt `plaintext` once per active device of the conversation peer.
    ///
    /// Fails without touching any ratchet when a device has no session yet:
    /// encrypting for only some devices would leave the others unable to read
    /// the message, and consumed message keys cannot be reused.
    pub(crate) fn encrypt_for_conversation(
        &mut self,
        conversation_id: Uuid,
        plaintext: &str,
    ) -> Result<Vec<DeviceEnvelope>, String> {
        let not_ready = || "Secure session not ready. Try again in a moment.".to_string();
        let peer = self
            .conversations
            .iter()
            .find(|conversation| conversation.id == conversation_id)
            .map(|conversation| conversation.peer.user_id)
            .ok_or_else(not_ready)?;
        let devices = self.peer_devices.get(&peer).cloned().unwrap_or_default();
        if devices.is_empty() {
            return Err(not_ready());
        }
        // Never encrypt to a device set the user has not approved: a silent
        // new device would receive a decryptable copy of everything.
        if self.device_changes.contains_key(&peer) {
            return Err(
                "This contact added or removed a device. Review it under Verify before sending."
                    .to_string(),
            );
        }
        let mut identities = Vec::with_capacity(devices.len());
        for device in &devices {
            let identity = self
                .device_identities
                .get(device)
                .ok_or_else(not_ready)?
                .clone();
            if !self.crypto.has_session(&identity) {
                return Err(not_ready());
            }
            identities.push(identity);
        }
        let mut envelopes = Vec::with_capacity(devices.len());
        for (device, identity) in devices.into_iter().zip(identities) {
            let message = self.crypto.encrypt(&identity, plaintext)?;
            envelopes.push(DeviceEnvelope {
                recipient_device_id: device,
                ciphertext: message.ciphertext,
                message_type: message.message_type,
            });
        }
        Ok(envelopes)
    }

    /// Encrypt a picked file, upload the opaque bytes (the image message that
    /// carries the key is sent once the upload lands).
    pub fn attach_file(&mut self, conversation_id: Uuid, name: &str, mime: &str, bytes: Vec<u8>) {
        if bytes.is_empty() || bytes.len() > MAX_ATTACHMENT_BYTES {
            self.error = Some("Attachments must be between 1 byte and 5 MB.".into());
            return;
        }
        let encrypted = match crate::crypto::encrypt_attachment(&bytes) {
            Ok(encrypted) => encrypted,
            Err(err) => {
                self.error = Some(err);
                return;
            }
        };
        let data = base64::engine::general_purpose::STANDARD.encode(&encrypted.ciphertext);
        self.request(
            Action::UploadAttachment {
                conversation_id,
                key: encrypted.key,
                nonce: encrypted.nonce,
                mime: mime.to_string(),
                name: name.to_string(),
            },
            vec![PendingCall::post(
                format!("/v1/chat/conversations/{conversation_id}/attachments"),
                json!({ "mime": mime, "data_base64": data, "encrypted": true }),
            )],
        );
    }

    /// Fetch and decrypt attachments of image messages whose key we already
    /// decrypted. Runs in the media slot, so it cancels no screen request.
    pub fn queue_attachment_downloads(&mut self) {
        let mut items = Vec::new();
        for message in &self.messages {
            if self.attachment_images.contains_key(&message.id) {
                continue;
            }
            let (Some(url), Some(plaintext)) = (
                message.attachment_url.as_ref(),
                self.plaintexts.get(&message.id),
            ) else {
                continue;
            };
            let Ok(payload) = serde_json::from_str::<AttachmentPayload>(plaintext) else {
                continue;
            };
            items.push(DownloadItem {
                message_id: message.id,
                url: url.clone(),
                key: payload.key,
                nonce: payload.nonce,
            });
        }
        if items.is_empty() {
            return;
        }
        let calls = items
            .iter()
            .map(|item| PendingCall::bytes(item.url.clone()))
            .collect();
        let context = self.context(calls);
        self.media
            .request(items.clone(), move |items| (items, execute_batch(context)));
    }

    /// Decrypt downloaded attachment bytes and hand them to the image decoder.
    fn apply_downloads(
        &mut self,
        items: Vec<DownloadItem>,
        results: Vec<Result<ApiResponse, String>>,
    ) {
        if self.image_cache.is_none() {
            let waker = self
                .image_waker
                .clone()
                .unwrap_or_else(|| std::sync::Arc::new(|| {}));
            self.image_cache = Some(ImageCache::new(waker));
        }
        for (item, result) in items.into_iter().zip(results) {
            let Ok(response) = result else { continue };
            if !response.ok() {
                continue;
            }
            let Some(bytes) = response.bytes else {
                continue;
            };
            let Ok(plaintext) = crate::crypto::decrypt_attachment(&item.key, &item.nonce, &bytes)
            else {
                continue;
            };
            let cache = self.image_cache.as_ref().expect("image cache exists");
            let image = cache.load(plaintext);
            self.attachment_images.insert(item.message_id, image);
        }
    }

    /// Remember a message plaintext, evicting the oldest entries beyond the
    /// bound. UUIDv7 message ids sort by time, so the smallest id is oldest.
    fn cache_plaintext(&mut self, message_id: Uuid, text: String) {
        self.plaintexts.insert(message_id, text);
        while self.plaintexts.len() > MAX_CACHED_PLAINTEXTS {
            let Some(oldest) = self.plaintexts.keys().min().copied() else {
                break;
            };
            self.plaintexts.remove(&oldest);
        }
    }

    /// True when every active device of the peer already has an Olm session.
    /// Unknown peers return false so a bundle is claimed on first contact.
    pub fn has_session_with(&self, peer: Uuid) -> bool {
        self.peer_devices.get(&peer).is_some_and(|devices| {
            !devices.is_empty()
                && devices.iter().all(|device| {
                    self.device_identities
                        .get(device)
                        .is_some_and(|identity| self.crypto.has_session(identity))
                })
        })
    }

    /// Identity key of the first active device of a peer: what the
    /// safety-number panel shows and verifies.
    pub fn peer_identity(&self, peer: Uuid) -> Option<&String> {
        let device = self.peer_devices.get(&peer)?.first()?;
        self.device_identities.get(device)
    }

    /// The fingerprint to compare with the peer of a conversation out of
    /// band, when we already know their device identity.
    pub fn safety_number_for(&self, peer: Uuid) -> Option<String> {
        let peer_identity = self.peer_identity(peer)?;
        Some(crate::crypto::safety_number(
            &self.crypto.identity_key(),
            peer_identity,
        ))
    }

    /// Mark (or unmark) one device identity as verified out of band.
    pub fn toggle_verified_device(&mut self, device: Uuid) {
        let Some(identity) = self.device_identities.get(&device).cloned() else {
            return;
        };
        if !self.verified.remove(&identity) {
            self.verified.insert(identity);
        }
        self.save_device();
    }

    /// One row per active peer device: device id, safety number, verified.
    pub fn peer_device_safety(&self, peer: Uuid) -> Vec<(Uuid, String, bool)> {
        let our_identity = self.crypto.identity_key();
        self.peer_devices
            .get(&peer)
            .into_iter()
            .flatten()
            .filter_map(|device| {
                let identity = self.device_identities.get(device)?;
                Some((
                    *device,
                    crate::crypto::safety_number(&our_identity, identity),
                    self.verified.contains(identity),
                ))
            })
            .collect()
    }

    /// Whether the peer's device set changed since the user approved it.
    pub fn has_device_change(&self, peer: Uuid) -> bool {
        self.device_changes.contains_key(&peer)
    }

    /// Accept the peer's current device set and resume sending.
    pub fn approve_peer_devices(&mut self, peer: Uuid) {
        if let Some(active) = self.peer_devices.get(&peer).cloned() {
            self.approved_devices.insert(peer, active);
            self.device_changes.remove(&peer);
            self.save_device();
        }
    }

    /// What to show for a message: known plaintext, the legacy body, or a
    /// placeholder when a ciphertext cannot be decrypted.
    pub fn message_text(&self, message: &Message) -> String {
        if let Some(text) = self.plaintexts.get(&message.id) {
            if let Ok(payload) = serde_json::from_str::<AttachmentPayload>(text) {
                return format!("📎 {}", payload.name);
            }
            return text.clone();
        }
        if message.ciphertext.is_some() {
            if Some(message.sender_id) == self.my_id() {
                "Encrypted message you sent".to_string()
            } else {
                "Unable to decrypt this message".to_string()
            }
        } else {
            message.body.clone()
        }
    }

    pub fn switch_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.open_conversation = None;
        match tab {
            Tab::Discover => self.refresh_discover(),
            Tab::Matches => self.request(
                Action::LoadMatches,
                vec![PendingCall::get("/v1/matching/matches")],
            ),
            Tab::Chats => self.request(
                Action::LoadConversations,
                vec![PendingCall::get("/v1/chat/conversations")],
            ),
            Tab::Profile => {
                let mut calls = vec![
                    PendingCall::get("/v1/profile/me"),
                    PendingCall::get("/v1/safety/settings"),
                    PendingCall::get("/v1/notifications/preferences"),
                    PendingCall::get("/v1/safety/blocks"),
                    PendingCall::get("/v1/safety/restrictions"),
                ];
                if let Some(me) = self.my_id() {
                    calls.push(PendingCall::get(format!("/v1/chat/users/{me}/devices")));
                }
                self.request(Action::LoadProfileTab, calls)
            }
        }
    }

    /// Reload nearby cards and the saved search preferences in one request,
    /// so the age range shown on Discover is the one stored on the server.
    pub fn refresh_discover(&mut self) {
        self.request(
            Action::LoadCards,
            vec![
                PendingCall::get("/v1/discovery/cards"),
                PendingCall::get("/v1/profile/me"),
            ],
        );
    }

    /// Skip the first card, but keep it undoable for a moment: the decision
    /// is only sent when the window closes or another decision needs the slot.
    pub fn skip_card(&mut self, pair_id: Uuid) {
        let Some(index) = self.cards.iter().position(|card| card.pair_id == pair_id) else {
            return;
        };
        let card = self.cards.remove(index);
        // Only one Skip stays undoable: the previous one goes out now.
        if self.pending_skip.is_some() {
            self.flush_pending_skip();
        }
        self.pending_skip = Some(PendingSkip {
            card,
            remaining: UNDO_WINDOW_SECONDS,
        });
        self.swipe_x = 0.0;
    }

    /// Put the skipped card back at the front of the deck. Nothing was sent,
    /// so this is a real undo, not a second decision.
    pub fn undo_skip(&mut self) {
        if let Some(pending) = self.pending_skip.take() {
            self.cards.insert(0, pending.card);
            self.swipe_x = 0.0;
            self.flash = Some("Card restored.".into());
        }
    }

    /// Send a Skip that was waiting for its undo window, if any.
    pub fn flush_pending_skip(&mut self) {
        let Some(pending) = self.pending_skip.take() else {
            return;
        };
        let pair_id = pending.card.pair_id;
        self.request(
            Action::Decide {
                pair_id,
                tag: false,
            },
            vec![PendingCall::post(
                format!("/v1/matching/pairs/{pair_id}/decision"),
                json!({ "decision": "skip" }),
            )],
        );
    }

    /// Open the age-range editor, prefilled from the last loaded preferences.
    pub fn begin_age_edit(&mut self) {
        self.editing_age = true;
    }

    /// Close the editor and put the fields back to the saved values.
    pub fn cancel_age_edit(&mut self) {
        self.editing_age = false;
        if let Some(prefs) = self
            .profile
            .as_ref()
            .and_then(|profile| profile.preferences.as_ref())
        {
            self.age_min = TextEdit::new(prefs.age_min.unwrap_or(18).to_string());
            self.age_max = TextEdit::new(prefs.age_max.unwrap_or(99).to_string());
        }
    }

    /// Persist the age range this person is looking for, then refresh cards.
    pub fn save_age_range(&mut self) {
        let mut min: i32 = self.age_min.text.trim().parse().unwrap_or(18);
        let mut max: i32 = self.age_max.text.trim().parse().unwrap_or(99);
        // A swapped range is a typo, not an error.
        if min > max {
            std::mem::swap(&mut min, &mut max);
        }
        min = min.clamp(18, 99);
        max = max.clamp(min, 99);
        self.age_min = TextEdit::new(min.to_string());
        self.age_max = TextEdit::new(max.to_string());
        self.request(
            Action::UpdateAgeRange,
            vec![
                PendingCall::put(
                    "/v1/profile/me/preferences",
                    json!({ "age_min": min, "age_max": max }),
                ),
                PendingCall::get("/v1/discovery/cards"),
            ],
        );
    }

    pub fn sign_out_locally(&mut self) {
        self.session = None;
        self.screen = Screen::Phone;
        self.tab = Tab::Discover;
        self.onboarding = Onboarding::default();
        self.cards.clear();
        self.matches.clear();
        self.conversations.clear();
        self.messages.clear();
        self.open_conversation = None;
        self.profile = None;
        self.safety = None;
        self.notification_prefs = None;
        self.blocked.clear();
        self.restrictions.clear();
        self.discovering = false;
        // Keep the device identity and its plaintext cache: signing back in
        // reuses it, and a different account resets it at sign-in. Only
        // re-derivable content is dropped.
        self.attachment_images.clear();
        self.show_safety = false;
        self.backup_passphrase = TextEdit::new("");
        self.my_devices.clear();
        self.device_pending = false;
        self.pin_set = false;
        self.pin_new = TextEdit::new("");
        self.pin_approve = TextEdit::new("");
    }

    pub fn route_after_onboarding(&mut self) {
        if self.onboarding.needs_birthdate {
            self.screen = Screen::Birthdate;
        } else if self.onboarding.needs_profile {
            self.screen = Screen::ProfileSetup;
        } else if self.onboarding.needs_interests || self.onboarding.needs_preferences {
            self.screen = Screen::Interests;
            self.request(
                Action::LoadInterests,
                vec![PendingCall::get("/v1/profile/interests")],
            );
        } else {
            self.screen = Screen::Main;
            self.tab = Tab::Discover;
            self.flash = Some("Welcome to ChummaTag.".into());
            self.refresh_discover();
        }
    }
}

/// Per-frame poll: apply finished network work. Returns true when the tree
/// needs to be rebuilt.
pub fn poll(state: &mut State, dt: f64, _tx: &mut Tx) -> bool {
    let mut changed = false;
    // Count down the undo window of a Skip; send it when it runs out and no
    // other request occupies the single slot.
    if let Some(pending) = &mut state.pending_skip {
        pending.remaining -= dt;
    }
    if state
        .pending_skip
        .as_ref()
        .is_some_and(|pending| pending.remaining <= 0.0)
        && !state.busy
    {
        state.flush_pending_skip();
        changed = true;
    }
    if let Some((action, results)) = state.latest.take() {
        state.busy = false;
        apply(state, action, results);
        changed = true;
    }
    if let Some(results) = state.registration.take() {
        apply_registration(state, results);
        changed = true;
    }
    if let Some((items, results)) = state.media.take() {
        state.apply_downloads(items, results);
        changed = true;
    }
    if let Some(result) = state.persistence.take() {
        match result {
            PersistResult::Loaded(loaded) => {
                state.keys_loaded = true;
                match *loaded {
                    Ok(Some(stored)) => {
                        if let Err(err) = state.adopt_device(stored) {
                            // Never overwrite the identity of another account
                            // or one we cannot read.
                            state.error = Some(err);
                        }
                    }
                    // No stored identity yet: make the key now so the first
                    // save after registration can persist everything.
                    Ok(None) => state.pickle_key = Some(random_pickle_key()),
                    Err(err) => state.error = Some(err),
                }
            }
            PersistResult::Saved(Ok(())) => {}
            PersistResult::Saved(Err(err)) => state.error = Some(err),
        }
        changed = true;
    }
    changed
}

fn apply_registration(state: &mut State, results: Vec<Result<ApiResponse, String>>) {
    let Some(Ok(response)) = results.into_iter().next() else {
        return;
    };
    if response.ok() {
        state.crypto.mark_keys_published();
        state.device_registered = true;
        state.one_time_keys_available = response.body["one_time_keys_available"].as_i64();
        state.keys_replenished = true;
        state.device_pending = response.body["status"].as_str() == Some("pending_approval");
        if state.device_pending {
            state.flash = Some(
                "This device is waiting for approval from another device of your account.".into(),
            );
        }
        state.save_device();
    } else {
        state.error = Some(response.error_message());
    }
}

fn apply(state: &mut State, action: Action, results: Vec<Result<ApiResponse, String>>) {
    // Carry refreshed tokens into the session first.
    for response in results.iter().flatten() {
        if let Some(tokens) = &response.tokens {
            if let Some(session) = &mut state.session {
                session.tokens = tokens.clone();
            }
        }
    }
    if let Some(Err(err)) = results.iter().find(|result| result.is_err()) {
        state.error = Some(err.clone());
        return;
    }
    let responses: Vec<ApiResponse> = results.into_iter().filter_map(Result::ok).collect();
    let Some(first) = responses.first() else {
        return;
    };
    if first.status == 401 {
        state.sign_out_locally();
        state.error = Some("Your session expired. Sign in again.".into());
        return;
    }
    if !first.ok() {
        state.error = Some(first.error_message());
        return;
    }

    match action {
        Action::RequestOtp => {
            state.otp = TextEdit::new("");
            state.screen = Screen::Otp;
            state.flash = Some("We sent you a code.".into());
        }
        Action::VerifyOtp => match parse::<VerifyResponse>(&first.body) {
            Some(verify) => {
                let user_id = verify.user.id;
                state.session = Some(Session {
                    user: verify.user,
                    tokens: Tokens {
                        access_token: verify.tokens.access_token,
                        refresh_token: verify.tokens.refresh_token,
                    },
                });
                // A stored identity belongs to whoever created it; never reuse
                // it for a different account.
                if state
                    .persisted_user
                    .is_some_and(|persisted| persisted != user_id)
                {
                    state.reset_device_identity();
                }
                state.persisted_user = Some(user_id);
                state.onboarding = verify.onboarding;
                state.route_after_onboarding();
                state.register_device();
            }
            None => state.error = Some("Unexpected response from the server.".into()),
        },
        Action::SetBirthdate => {
            state.onboarding.needs_birthdate = false;
            state.route_after_onboarding();
        }
        Action::SaveProfile => {
            state.onboarding.needs_profile = false;
            state.route_after_onboarding();
        }
        Action::LoadInterests => {
            if let Some(catalog) = parse::<InterestCatalogResponse>(&first.body) {
                state.interests_catalog = catalog.interests;
            }
        }
        Action::SaveInterests => {
            state.onboarding.needs_interests = false;
            state.onboarding.needs_preferences = false;
            state.route_after_onboarding();
        }
        Action::StartSession => match parse::<DiscoverySession>(&first.body) {
            Some(session) => {
                state.discovering = session.status == "active";
                state.flash = Some("Discovering nearby. Keep the app open.".into());
                state.request(
                    Action::LoadCards,
                    vec![PendingCall::get("/v1/discovery/cards")],
                );
            }
            None => state.error = Some("Unexpected response from the server.".into()),
        },
        Action::StopSession => {
            state.discovering = false;
            state.cards.clear();
            // Stopping ends any undo window: the held Skip is dropped with the deck.
            state.pending_skip = None;
            state.swipe_x = 0.0;
            state.flash = Some("Discovery stopped.".into());
        }
        Action::LoadCards => {
            if let Some(paths) = parse::<CrossedPathsResponse>(&first.body) {
                state.cards = paths.cards;
            }
            // A card waiting in the undo window is not on the server's deck
            // yet: keep it out of the list so Undo never duplicates it.
            if let Some(pending) = &state.pending_skip {
                state
                    .cards
                    .retain(|card| card.pair_id != pending.card.pair_id);
            }
            // The same request carries the saved search preferences, so the
            // age range on Discover is never a guess.
            if let Some(profile) = responses
                .get(1)
                .filter(|response| response.ok())
                .and_then(|response| parse::<MyProfileResponse>(&response.body))
            {
                if !state.editing_age {
                    if let Some(prefs) = &profile.preferences {
                        state.age_min = TextEdit::new(prefs.age_min.unwrap_or(18).to_string());
                        state.age_max = TextEdit::new(prefs.age_max.unwrap_or(99).to_string());
                    }
                }
                state.profile = Some(profile);
            }
        }
        Action::UpdateAgeRange => {
            if let Some(prefs) = parse::<Preferences>(&first.body) {
                match &mut state.profile {
                    Some(profile) => profile.preferences = Some(prefs),
                    None => {
                        state.profile = Some(MyProfileResponse {
                            profile: None,
                            preferences: Some(prefs),
                            onboarding: Onboarding::default(),
                        })
                    }
                }
            }
            state.editing_age = false;
            state.flash = Some("Age range saved.".into());
            if let Some(response) = responses.get(1) {
                if let Some(paths) = parse::<CrossedPathsResponse>(&response.body) {
                    state.cards = paths.cards;
                }
            }
        }
        Action::Decide { pair_id, tag } => {
            state.cards.retain(|card| card.pair_id != pair_id);
            state.swipe_x = 0.0;
            // The batch may carry an earlier held Skip first: this decision's
            // own answer is the last one.
            if let Some(decision) = responses
                .last()
                .and_then(|response| parse::<DecisionResponse>(&response.body))
            {
                match decision.status.as_str() {
                    "matched" => state.flash = Some("Mutual Tag! Say hi in Chats.".into()),
                    "waiting" if tag => {
                        state.flash = Some("Tag sent. You'll match only if they tag back.".into())
                    }
                    _ => {}
                }
            }
        }
        Action::LoadMatches => {
            if let Some(list) = parse::<MatchListResponse>(&first.body) {
                state.matches = list.matches;
            }
        }
        Action::Unmatch { match_id, peer_id } => {
            state.matches.retain(|matched| matched.id != match_id);
            let conversation_id = state
                .conversations
                .iter()
                .find(|conversation| conversation.peer.user_id == peer_id)
                .map(|conversation| conversation.id);
            state
                .conversations
                .retain(|conversation| conversation.peer.user_id != peer_id);
            if conversation_id.is_some() && state.open_conversation == conversation_id {
                state.open_conversation = None;
                state.messages.clear();
                state.show_safety = false;
            }
            state.flash = Some("Chat ended. The messages are deleted for both of you.".into());
        }
        Action::BlockUser { peer_id } => {
            let conversation_id = state
                .conversations
                .iter()
                .find(|conversation| conversation.peer.user_id == peer_id)
                .map(|conversation| conversation.id);
            state
                .matches
                .retain(|matched| matched.peer.user_id != peer_id);
            state
                .conversations
                .retain(|conversation| conversation.peer.user_id != peer_id);
            if conversation_id.is_some() && state.open_conversation == conversation_id {
                state.open_conversation = None;
                state.messages.clear();
                state.show_safety = false;
            }
            state.flash = Some("Blocked. The chat is deleted for both of you.".into());
        }
        Action::LoadConversations => {
            if let Some(list) = parse::<ConversationListResponse>(&first.body) {
                state.conversations = list.conversations;
            }
        }
        Action::LoadConversationForPeer { peer_id } => {
            let Some(list) = parse::<ConversationListResponse>(&first.body) else {
                state.error = Some("Could not load conversations. Try again.".into());
                return;
            };
            state.conversations = list.conversations;
            let Some(id) = state
                .conversations
                .iter()
                .find(|conversation| conversation.peer.user_id == peer_id)
                .map(|conversation| conversation.id)
            else {
                state.flash = Some(
                    "Your match is ready. The chat is still being prepared; try again shortly."
                        .into(),
                );
                return;
            };

            state.register_device();
            let claim_bundle = !state.has_session_with(peer_id);
            let mut calls = vec![
                PendingCall::get(format!("/v1/chat/conversations/{id}/messages")),
                PendingCall::get(format!("/v1/chat/users/{peer_id}/devices")),
            ];
            if claim_bundle {
                calls.push(PendingCall::get(format!("/v1/chat/users/{peer_id}/bundle")));
            }
            calls.push(PendingCall::get(format!(
                "/v1/chat/transparency/users/{peer_id}"
            )));
            state.request(
                Action::OpenConversation {
                    id,
                    peer: peer_id,
                    claim_bundle,
                },
                calls,
            );
        }
        Action::OpenConversation {
            id,
            peer,
            claim_bundle,
        } => {
            state.open_conversation = Some(id);
            let mut crypto_changed = false;
            if let Some(list) = parse::<MessageListResponse>(&first.body) {
                state.messages = list.messages;
            }
            // Claiming a bundle happens before the directory is refreshed so
            // a changed identity key is still compared with what we knew.
            if claim_bundle {
                match responses.get(2) {
                    Some(response) if response.ok() => {
                        if let Some(bundles) = parse::<PreKeyBundleResponse>(&response.body) {
                            for bundle in bundles.devices {
                                if let Some(known) = state.device_identities.get(&bundle.device_id)
                                {
                                    if known != &bundle.identity_key {
                                        state.flash =
                                            Some("This contact's encryption key changed.".into());
                                    }
                                }
                                state
                                    .device_identities
                                    .insert(bundle.device_id, bundle.identity_key.clone());
                                let devices = state.peer_devices.entry(peer).or_default();
                                if !devices.contains(&bundle.device_id) {
                                    devices.push(bundle.device_id);
                                }
                                crypto_changed = true;
                                if !state.crypto.has_session(&bundle.identity_key) {
                                    if let Err(err) = state.crypto.establish_outbound(
                                        &bundle.identity_key,
                                        &bundle.one_time_key.public_key,
                                    ) {
                                        state.error = Some(err);
                                    }
                                }
                            }
                        }
                    }
                    Some(response) => state.error = Some(response.error_message()),
                    None => {}
                }
            }
            // The peer's device directory maps each message's sender device to
            // the identity key of the Olm session that produced it. Revoked
            // devices stay mapped so older messages remain attributable.
            if let Some(devices) = responses
                .get(1)
                .filter(|response| response.ok())
                .and_then(|response| parse::<DeviceListResponse>(&response.body))
            {
                let mut active = Vec::new();
                for device in devices.devices {
                    state
                        .device_identities
                        .insert(device.device_id, device.identity_key);
                    if device.revoked_at.is_none() {
                        active.push(device.device_id);
                    }
                }
                state.peer_devices.insert(peer, active.clone());
                match state.approved_devices.get(&peer) {
                    // First contact: trust on first use, then pin the set.
                    None => {
                        state.approved_devices.insert(peer, active);
                        crypto_changed = true;
                    }
                    Some(approved) => {
                        let changed = active.iter().any(|d| !approved.contains(d))
                            || approved.iter().any(|d| !active.contains(d));
                        if changed {
                            let new: Vec<Uuid> = active
                                .iter()
                                .filter(|d| !approved.contains(d))
                                .copied()
                                .collect();
                            state.device_changes.insert(peer, new);
                        } else {
                            state.device_changes.remove(&peer);
                        }
                    }
                }
            }
            // Verify the peer's device key history: hash chain, signed
            // checkpoint, and the pin from last time.
            if let Some(response) = responses.get(2 + usize::from(claim_bundle)) {
                if response.ok() {
                    match verify_transparency(state, peer, &response.body) {
                        Ok(changed) => crypto_changed |= changed,
                        Err(err) => {
                            state.error = Some(format!(
                                "Security warning: this contact's key history could not be verified ({err})."
                            ));
                        }
                    }
                }
            } // Decrypt in chronological order: a pre-key message establishes the
              // inbound session that later messages from the same device use.
            let my_id = state.my_id();
            let my_device = state.device_id;
            let pending: Vec<(Uuid, String, String)> = state
                .messages
                .iter()
                .filter(|message| {
                    Some(message.sender_id) != my_id && !state.plaintexts.contains_key(&message.id)
                })
                .filter_map(|message| {
                    // A message carries one envelope per device of ours: only
                    // the one addressed to this device can be decrypted here.
                    // Legacy messages have a single top-level ciphertext.
                    let ciphertext = message
                        .envelopes
                        .iter()
                        .find(|envelope| Some(envelope.recipient_device_id) == my_device)
                        .map(|envelope| envelope.ciphertext.clone())
                        .or_else(|| {
                            if message.envelopes.is_empty() {
                                message.ciphertext.clone()
                            } else {
                                None
                            }
                        })?;
                    let identity = state
                        .device_identities
                        .get(&message.sender_device_id?)?
                        .clone();
                    Some((message.id, identity, ciphertext))
                })
                .collect();
            for (message_id, identity, ciphertext) in pending {
                if let Ok(text) = state.crypto.decrypt(&identity, &ciphertext) {
                    state.cache_plaintext(message_id, text);
                    crypto_changed = true;
                }
            }
            if crypto_changed {
                state.save_device();
            }
            state.queue_attachment_downloads();
            let last_unread = state
                .messages
                .iter()
                .rev()
                .find(|m| Some(m.sender_id) != my_id && m.read_at.is_none())
                .map(|m| m.id);
            if let Some(message_id) = last_unread {
                state.request(
                    Action::MarkRead {
                        conversation_id: id,
                        message_id,
                    },
                    vec![PendingCall::post(
                        format!("/v1/chat/conversations/{id}/read"),
                        json!({ "message_id": message_id }),
                    )],
                );
            }
        }
        Action::SendMessage {
            conversation_id: _,
            plaintext,
        } => {
            if let Some(message) = parse::<Message>(&first.body) {
                state.cache_plaintext(message.id, plaintext);
                state.messages.push(message);
                // The ratchet advanced: persist it.
                state.save_device();
                state.queue_attachment_downloads();
            }
            state.message = TextEdit::new("");
        }
        Action::UploadAttachment {
            conversation_id,
            key,
            nonce,
            mime,
            name,
        } => {
            let Some(upload) = parse::<AttachmentUploadResponse>(&first.body) else {
                state.error = Some("Unexpected response from the server.".into());
                return;
            };
            // The attachment key travels inside the Olm message, never beside
            // the ciphertext.
            let payload = AttachmentPayload {
                v: 1,
                attachment_id: upload.attachment_id,
                key,
                nonce,
                mime,
                name,
            };
            let plaintext = serde_json::to_string(&payload).unwrap_or_default();
            let envelopes = match state.encrypt_for_conversation(conversation_id, &plaintext) {
                Ok(envelopes) => envelopes,
                Err(err) => {
                    state.error = Some(err);
                    return;
                }
            };
            let device_id = state.device_id;
            state.request(
                Action::SendMessage {
                    conversation_id,
                    plaintext,
                },
                vec![PendingCall::post(
                    format!("/v1/chat/conversations/{conversation_id}/messages"),
                    json!({
                        "kind": "image",
                        "attachment_id": upload.attachment_id,
                        "device_id": device_id,
                        "envelopes": envelopes,
                    }),
                )],
            );
        }
        Action::MarkRead { .. } => {}
        Action::LoadProfileTab => {
            state.profile = responses
                .first()
                .and_then(|r| parse::<MyProfileResponse>(&r.body));
            state.safety = responses
                .get(1)
                .and_then(|r| parse::<SafetySettings>(&r.body));
            state.notification_prefs = responses
                .get(2)
                .and_then(|r| parse::<NotificationPreferences>(&r.body));
            state.blocked = responses
                .get(3)
                .and_then(|r| parse::<BlockedUsersResponse>(&r.body))
                .map(|r| r.users)
                .unwrap_or_default();
            state.restrictions = responses
                .get(4)
                .and_then(|r| parse::<RestrictionListResponse>(&r.body))
                .map(|r| r.restrictions)
                .unwrap_or_default();
            state.my_devices = responses
                .get(5)
                .and_then(|r| parse::<DeviceListResponse>(&r.body))
                .map(|r| r.devices)
                .unwrap_or_default();
            state.pin_set = responses
                .get(5)
                .and_then(|r| parse::<DeviceListResponse>(&r.body))
                .map(|r| r.approval_pin_set)
                .unwrap_or(false);
        }
        Action::ApproveDevice { .. } => {
            state.my_devices = responses
                .get(1)
                .and_then(|r| parse::<DeviceListResponse>(&r.body))
                .map(|r| r.devices)
                .unwrap_or_default();
            state.flash = Some("Device approved.".into());
        }
        Action::SetApprovalPin => {
            state.pin_set = true;
            state.pin_new = TextEdit::new("");
            state.flash = Some("Approval PIN saved.".into());
        }
        Action::ApproveWithPin { .. } => {
            if let Some(list) = responses
                .get(1)
                .and_then(|r| parse::<DeviceListResponse>(&r.body))
            {
                state.my_devices = list.devices;
                state.pin_set = list.approval_pin_set;
            }
            state.device_pending = false;
            state.pin_approve = TextEdit::new("");
            state.flash = Some("Device approved.".into());
        }
        Action::UpdateSafety { .. } => {
            state.safety = parse::<SafetySettings>(&first.body);
            state.flash = Some("Safety settings saved.".into());
        }
        Action::UpdateNotifications { .. } => {
            state.notification_prefs = parse::<NotificationPreferences>(&first.body);
            state.flash = Some("Notification settings saved.".into());
        }
        Action::Unblock { user_id } => {
            state.blocked.retain(|blocked| blocked.user_id != user_id);
            state.flash = Some("Unblocked.".into());
        }
        Action::Logout => {
            state.sign_out_locally();
            state.flash = Some("Signed out.".into());
        }
        Action::DeleteAccount => {
            state.sign_out_locally();
            state.flash = Some("Your account has been deleted.".into());
        }
    }
}

/// Turn an API error body into a user-facing line (used by screens for
/// inline validation too).
pub fn api_error_message(body: &Value) -> Option<String> {
    body.get("error")?
        .get("message")?
        .as_str()
        .map(str::to_string)
}

/// Verify a peer's device key log: the hash chain, the signed checkpoint and
/// the pin from last time. Returns whether the pin changed (so it is saved).
fn verify_transparency(state: &mut State, peer: Uuid, body: &Value) -> Result<bool, String> {
    let log: KeyTransparencyResponse =
        serde_json::from_value(body.clone()).map_err(|_| "malformed key log".to_string())?;
    for pair in log.entries.windows(2) {
        if pair[0].entry_hash != pair[1].prev_hash {
            return Err("the key log chain is broken".into());
        }
    }
    match log.entries.last() {
        Some(head) => {
            if log.checkpoint.seq != head.seq || log.checkpoint.head_hash != head.entry_hash {
                return Err("the checkpoint does not match the log".into());
            }
        }
        None => {
            if log.checkpoint.seq != 0 {
                return Err("the checkpoint claims entries the log does not show".into());
            }
        }
    }
    let public = hex_to_base64(&log.checkpoint.public_key)
        .ok_or_else(|| "bad checkpoint key".to_string())?;
    let signature = hex_to_base64(&log.checkpoint.signature)
        .ok_or_else(|| "bad checkpoint signature".to_string())?;
    let key = vodozemac::Ed25519PublicKey::from_base64(&public)
        .map_err(|_| "bad checkpoint key".to_string())?;
    let signature = vodozemac::Ed25519Signature::from_base64(&signature)
        .map_err(|_| "bad checkpoint signature".to_string())?;
    let statement = format!(
        "chummatag-transparency-checkpoint:v1:{}:{}",
        log.checkpoint.seq, log.checkpoint.head_hash
    );
    key.verify(statement.as_bytes(), &signature)
        .map_err(|_| "the checkpoint signature is invalid".to_string())?;

    if let Some((_, pinned_seq, pinned_head)) =
        state.transparency.iter().find(|(user, _, _)| *user == peer)
    {
        if log.checkpoint.seq < *pinned_seq {
            return Err("the server went backwards".into());
        }
        if *pinned_seq > 0 {
            let found = log
                .entries
                .iter()
                .find(|entry| entry.seq == *pinned_seq)
                .map(|entry| &entry.entry_hash);
            if found != Some(pinned_head) {
                return Err("the device history was rewritten".into());
            }
        }
    }
    match state
        .transparency
        .iter_mut()
        .find(|(user, _, _)| *user == peer)
    {
        Some(pin) => {
            let changed = pin.1 != log.checkpoint.seq || pin.2 != log.checkpoint.head_hash;
            pin.1 = log.checkpoint.seq;
            pin.2 = log.checkpoint.head_hash;
            Ok(changed)
        }
        None => {
            state
                .transparency
                .push((peer, log.checkpoint.seq, log.checkpoint.head_hash));
            Ok(true)
        }
    }
}

/// Hex string to base64, for the vodozemac verifier.
fn hex_to_base64(hex: &str) -> Option<String> {
    let hex = hex.trim();
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect();
    Some(base64::engine::general_purpose::STANDARD.encode(bytes?))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onboarding_routing_prefers_birthdate_then_profile_then_interests() {
        let mut state = State::default();
        state.session = Some(Session::default());
        state.onboarding = Onboarding {
            needs_birthdate: true,
            ..Onboarding::default()
        };
        state.route_after_onboarding();
        assert_eq!(state.screen, Screen::Birthdate);

        state.onboarding = Onboarding {
            needs_profile: true,
            ..Onboarding::default()
        };
        state.route_after_onboarding();
        assert_eq!(state.screen, Screen::ProfileSetup);

        state.onboarding = Onboarding {
            needs_interests: true,
            ..Onboarding::default()
        };
        state.route_after_onboarding();
        assert_eq!(state.screen, Screen::Interests);

        state.onboarding = Onboarding::default();
        state.route_after_onboarding();
        assert_eq!(state.screen, Screen::Main);
    }

    #[test]
    fn error_body_is_extracted_when_present() {
        let body = json!({ "error": { "code": "conflict", "message": "already done" } });
        assert_eq!(api_error_message(&body).as_deref(), Some("already done"));
        assert_eq!(api_error_message(&json!({})), None);
    }

    #[test]
    fn skip_is_held_for_undo_and_undo_restores_the_card() {
        let mut state = State::default();
        let card = EncounterCard {
            card_id: Uuid::new_v4(),
            pair_id: Uuid::new_v4(),
            shared_interests: vec![],
            shared_languages: vec![],
        };
        let pair = card.pair_id;
        state.cards = vec![card];
        state.skip_card(pair);
        assert!(state.cards.is_empty(), "the card leaves the deck at once");
        assert!(
            state.pending_skip.is_some(),
            "the decision is held, not sent"
        );
        state.undo_skip();
        assert_eq!(state.cards.len(), 1, "undo puts the card back");
        assert_eq!(state.cards[0].pair_id, pair);
        assert!(state.pending_skip.is_none());
    }

    fn response(body: Value) -> ApiResponse {
        ApiResponse {
            status: 200,
            body,
            bytes: None,
            tokens: None,
        }
    }

    fn message_json(message: &Message) -> Value {
        json!({
            "id": message.id,
            "conversation_id": message.conversation_id,
            "sender_id": message.sender_id,
            "kind": message.kind,
            "body": message.body,
            "created_at": message.created_at,
            "read_at": message.read_at,
            "ciphertext": message.ciphertext,
            "message_type": message.message_type,
            "sender_device_id": message.sender_device_id,
            "envelopes": message.envelopes,
        })
    }

    fn peer_message(conversation: Uuid, peer: Uuid, device: Uuid, ciphertext: &str) -> Message {
        Message {
            id: Uuid::new_v4(),
            conversation_id: conversation,
            sender_id: peer,
            kind: "text".into(),
            body: String::new(),
            created_at: chrono::Utc::now(),
            read_at: Some(chrono::Utc::now()),
            ciphertext: Some(ciphertext.to_string()),
            message_type: Some("normal".into()),
            sender_device_id: Some(device),
            envelopes: Vec::new(),
            attachment_id: None,
            attachment_url: None,
        }
    }

    #[test]
    fn opening_a_conversation_decrypts_peer_messages_once() {
        let (me, peer, peer_device, conversation) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );

        // Bob (the peer) opens a session with Alice (this device) and sends a
        // pre-key message followed by a normal one.
        let mut alice = DeviceCrypto::new();
        let one_time_keys = alice.generate_one_time_keys(1);
        let alice_identity = alice.identity_key();
        let mut bob = DeviceCrypto::new();
        let bob_identity = bob.identity_key();
        bob.establish_outbound(&alice_identity, &one_time_keys[0].public_key)
            .expect("bob opens a session with alice");
        let first = bob
            .encrypt(&alice_identity, "hello alice")
            .expect("pre-key");
        let second = bob.encrypt(&alice_identity, "second").expect("next");
        // Until Bob hears back, every message is wrapped as a pre-key message.
        assert!(first.is_pre_key() && second.is_pre_key());

        let mut state = State::default();
        let mut session = Session::default();
        session.user.id = me;
        state.session = Some(session);
        state.crypto = alice;

        let first_message = peer_message(conversation, peer, peer_device, &first.ciphertext);
        let second_message = peer_message(conversation, peer, peer_device, &second.ciphertext);
        let devices = json!({
            "devices": [{ "device_id": peer_device, "identity_key": bob_identity }],
        });
        let action = Action::OpenConversation {
            id: conversation,
            peer,
            claim_bundle: false,
        };
        let history = |messages: &[&Message]| {
            json!({
                "messages": messages.iter().map(|m| message_json(m)).collect::<Vec<_>>(),
                "has_more": false,
            })
        };
        apply(
            &mut state,
            action.clone(),
            vec![
                Ok(response(history(&[&first_message, &second_message]))),
                Ok(response(devices.clone())),
            ],
        );
        assert_eq!(
            state.plaintexts.get(&first_message.id).map(String::as_str),
            Some("hello alice"),
            "pre-key message establishes the inbound session"
        );
        assert_eq!(
            state.plaintexts.get(&second_message.id).map(String::as_str),
            Some("second"),
            "the following message uses that session"
        );

        // Reopening must not decrypt those again (message keys are single-use)
        // and the session still advances for new messages.
        let third = bob.encrypt(&alice_identity, "third").expect("normal");
        let third_message = peer_message(conversation, peer, peer_device, &third.ciphertext);
        apply(
            &mut state,
            action,
            vec![
                Ok(response(history(&[
                    &first_message,
                    &second_message,
                    &third_message,
                ]))),
                Ok(response(devices)),
            ],
        );
        assert_eq!(
            state.plaintexts.get(&third_message.id).map(String::as_str),
            Some("third")
        );
        assert_eq!(state.plaintexts.len(), 3);
    }

    #[test]
    fn message_text_uses_known_plaintext_or_a_placeholder() {
        let (me, peer) = (Uuid::new_v4(), Uuid::new_v4());
        let mut state = State::default();
        let mut session = Session::default();
        session.user.id = me;
        state.session = Some(session);

        let own = peer_message(Uuid::new_v4(), me, Uuid::new_v4(), "own");
        let received = peer_message(Uuid::new_v4(), peer, Uuid::new_v4(), "received");
        let legacy = Message {
            ciphertext: None,
            body: "legacy plaintext".into(),
            ..peer_message(Uuid::new_v4(), peer, Uuid::new_v4(), "")
        };

        assert_eq!(state.message_text(&own), "Encrypted message you sent");
        assert_eq!(
            state.message_text(&received),
            "Unable to decrypt this message"
        );
        assert_eq!(state.message_text(&legacy), "legacy plaintext");

        state.plaintexts.insert(received.id, "decrypted".into());
        assert_eq!(state.message_text(&received), "decrypted");
    }

    #[test]
    fn attachment_payloads_render_as_a_file_label() {
        let (me, peer) = (Uuid::new_v4(), Uuid::new_v4());
        let mut state = State::default();
        let mut session = Session::default();
        session.user.id = me;
        state.session = Some(session);

        let message = peer_message(Uuid::new_v4(), peer, Uuid::new_v4(), "payload");
        let payload = AttachmentPayload {
            v: 1,
            attachment_id: Uuid::new_v4(),
            key: [1u8; 32],
            nonce: [2u8; 12],
            mime: "image/png".into(),
            name: "photo.png".into(),
        };
        state
            .plaintexts
            .insert(message.id, serde_json::to_string(&payload).unwrap());
        assert_eq!(state.message_text(&message), "📎 photo.png");
    }

    #[test]
    fn safety_number_needs_the_peer_identity() {
        let (peer, device) = (Uuid::new_v4(), Uuid::new_v4());
        let mut state = State::default();
        assert!(state.safety_number_for(peer).is_none());
        state.peer_devices.insert(peer, vec![device]);
        assert!(
            state.safety_number_for(peer).is_none(),
            "a device id without its identity key is not enough"
        );
        state
            .device_identities
            .insert(device, "peer-identity".into());
        let number = state.safety_number_for(peer).expect("number");
        assert_eq!(number.split(' ').count(), 12);
    }

    /// A conversation summary for `peer`, so send helpers can resolve it.
    fn conversation_with(id: Uuid, peer: Uuid) -> ConversationSummary {
        ConversationSummary {
            id,
            match_id: Uuid::new_v4(),
            peer: PeerSummary {
                user_id: peer,
                display_name: "Bob".into(),
                avatar_url: None,
            },
            updated_at: chrono::Utc::now(),
            last_message: None,
            unread_count: 0,
            status: "open".into(),
        }
    }

    fn signed_in() -> State {
        let mut state = State::default();
        let mut session = Session::default();
        session.user.id = Uuid::new_v4();
        state.session = Some(session);
        state
    }

    #[test]
    fn opening_a_conversation_decrypts_only_the_envelope_for_this_device() {
        let (peer, conversation) = (Uuid::new_v4(), Uuid::new_v4());
        let my_device = Uuid::new_v4();
        let my_other_device = Uuid::new_v4();
        let (peer_phone, peer_tablet) = (Uuid::new_v4(), Uuid::new_v4());

        // Alice (this app) publishes two one-time keys; Bob's phone and
        // tablet each open their own Olm session with her.
        let mut alice = DeviceCrypto::new();
        let alice_identity = alice.identity_key();
        let alice_keys = alice.generate_one_time_keys(2);
        let mut phone = DeviceCrypto::new();
        let phone_identity = phone.identity_key();
        phone
            .establish_outbound(&alice_identity, &alice_keys[0].public_key)
            .unwrap();
        let mut tablet = DeviceCrypto::new();
        let tablet_identity = tablet.identity_key();
        tablet
            .establish_outbound(&alice_identity, &alice_keys[1].public_key)
            .unwrap();
        let to_phone = phone.encrypt(&alice_identity, "for my phone").unwrap();
        let to_tablet = tablet.encrypt(&alice_identity, "for my tablet").unwrap();

        // The message has one envelope per Alice device; only the phone one is
        // addressed to this device.
        let mut message = peer_message(conversation, peer, peer_phone, "");
        message.ciphertext = None;
        message.message_type = None;
        message.envelopes = vec![
            DeviceEnvelope {
                recipient_device_id: my_device,
                ciphertext: to_phone.ciphertext,
                message_type: to_phone.message_type,
            },
            DeviceEnvelope {
                recipient_device_id: my_other_device,
                ciphertext: to_tablet.ciphertext,
                message_type: to_tablet.message_type,
            },
        ];

        let mut state = signed_in();
        state.crypto = alice;
        state.device_id = Some(my_device);
        let devices = json!({
            "devices": [
                { "device_id": peer_phone, "identity_key": phone_identity },
                { "device_id": peer_tablet, "identity_key": tablet_identity },
            ],
        });
        let history = json!({ "messages": [message_json(&message)], "has_more": false });
        apply(
            &mut state,
            Action::OpenConversation {
                id: conversation,
                peer,
                claim_bundle: false,
            },
            vec![Ok(response(history)), Ok(response(devices))],
        );
        assert_eq!(
            state.plaintexts.get(&message.id).map(String::as_str),
            Some("for my phone")
        );
        assert_eq!(
            state.plaintexts.len(),
            1,
            "the other device's copy is ignored"
        );
    }

    #[test]
    fn device_directory_maps_revoked_devices_but_only_active_ones_are_fanned_out() {
        let (peer, conversation) = (Uuid::new_v4(), Uuid::new_v4());
        let (active, revoked) = (Uuid::new_v4(), Uuid::new_v4());
        let mut state = signed_in();
        let devices = json!({
            "devices": [
                { "device_id": active, "identity_key": "active-key", "revoked_at": null },
                { "device_id": revoked, "identity_key": "revoked-key",
                  "revoked_at": "2026-01-01T00:00:00Z" },
            ],
        });
        apply(
            &mut state,
            Action::OpenConversation {
                id: conversation,
                peer,
                claim_bundle: false,
            },
            vec![
                Ok(response(json!({ "messages": [], "has_more": false }))),
                Ok(response(devices)),
            ],
        );
        assert_eq!(
            state.device_identities.get(&revoked).map(String::as_str),
            Some("revoked-key"),
            "old messages from a revoked device stay attributable"
        );
        assert_eq!(state.peer_devices.get(&peer), Some(&vec![active]));
    }

    #[test]
    fn sending_requires_a_session_for_every_active_device_then_fans_out() {
        let (peer, conversation) = (Uuid::new_v4(), Uuid::new_v4());
        let (phone, tablet) = (Uuid::new_v4(), Uuid::new_v4());

        let alice = DeviceCrypto::new();
        let alice_identity = alice.identity_key();
        let mut phone_crypto = DeviceCrypto::new();
        let phone_identity = phone_crypto.identity_key();
        let mut tablet_crypto = DeviceCrypto::new();
        let tablet_identity = tablet_crypto.identity_key();
        let phone_keys = phone_crypto.generate_one_time_keys(1);
        let tablet_keys = tablet_crypto.generate_one_time_keys(1);

        let mut state = signed_in();
        state.device_id = Some(Uuid::new_v4());
        state.conversations = vec![conversation_with(conversation, peer)];
        state.peer_devices.insert(peer, vec![phone, tablet]);
        state
            .device_identities
            .insert(phone, phone_identity.clone());
        state
            .device_identities
            .insert(tablet, tablet_identity.clone());
        state.crypto = alice;

        // One session is missing: refuse before any ratchet advances.
        state
            .crypto
            .establish_outbound(&phone_identity, &phone_keys[0].public_key)
            .unwrap();
        assert!(state.encrypt_for_conversation(conversation, "hi").is_err());

        state
            .crypto
            .establish_outbound(&tablet_identity, &tablet_keys[0].public_key)
            .unwrap();
        let envelopes = state.encrypt_for_conversation(conversation, "hi").unwrap();
        assert_eq!(envelopes.len(), 2);
        assert_eq!(envelopes[0].recipient_device_id, phone);
        assert_eq!(envelopes[1].recipient_device_id, tablet);
        assert_eq!(
            phone_crypto
                .decrypt(&alice_identity, &envelopes[0].ciphertext)
                .unwrap(),
            "hi"
        );
        assert_eq!(
            tablet_crypto
                .decrypt(&alice_identity, &envelopes[1].ciphertext)
                .unwrap(),
            "hi"
        );

        // A changed device set pauses sending until the user approves it.
        state.device_changes.insert(peer, vec![]);
        assert!(state.has_device_change(peer));
        assert!(state
            .encrypt_for_conversation(conversation, "again")
            .is_err());
        state.approve_peer_devices(peer);
        assert!(!state.has_device_change(peer));
        assert_eq!(
            state.approved_devices.get(&peer),
            Some(&vec![phone, tablet])
        );
    }

    #[test]
    fn claiming_bundles_opens_a_session_per_device_and_alerts_on_key_change() {
        let (peer, conversation) = (Uuid::new_v4(), Uuid::new_v4());
        let (phone, tablet) = (Uuid::new_v4(), Uuid::new_v4());
        let mut phone_crypto = DeviceCrypto::new();
        let phone_identity = phone_crypto.identity_key();
        let mut tablet_crypto = DeviceCrypto::new();
        let tablet_identity = tablet_crypto.identity_key();
        let phone_keys = phone_crypto.generate_one_time_keys(1);
        let tablet_keys = tablet_crypto.generate_one_time_keys(1);

        let mut state = signed_in();
        // The phone was seen before with a different identity key.
        state
            .device_identities
            .insert(phone, "the-old-phone-key".into());
        let bundles = json!({
            "devices": [
                { "device_id": phone, "identity_key": phone_identity,
                  "one_time_key": { "key_id": phone_keys[0].key_id,
                                    "public_key": phone_keys[0].public_key } },
                { "device_id": tablet, "identity_key": tablet_identity,
                  "one_time_key": { "key_id": tablet_keys[0].key_id,
                                    "public_key": tablet_keys[0].public_key } },
            ],
        });
        let devices = json!({
            "devices": [
                { "device_id": phone, "identity_key": phone_identity },
                { "device_id": tablet, "identity_key": tablet_identity },
            ],
        });
        apply(
            &mut state,
            Action::OpenConversation {
                id: conversation,
                peer,
                claim_bundle: true,
            },
            vec![
                Ok(response(json!({ "messages": [], "has_more": false }))),
                Ok(response(devices)),
                Ok(response(bundles)),
            ],
        );
        assert!(
            state
                .flash
                .as_deref()
                .is_some_and(|flash| flash.contains("encryption key changed")),
            "a changed device identity raises the alert"
        );
        assert_eq!(
            state.device_identities.get(&phone).map(String::as_str),
            Some(phone_identity.as_str())
        );
        assert_eq!(
            state.peer_devices.get(&peer),
            Some(&vec![phone, tablet]),
            "the directory lists both active devices"
        );
        assert!(
            state.has_session_with(peer),
            "a session was opened with every active device"
        );
    }

    fn stored_identity(user: Option<Uuid>) -> StoredDevice {
        let pickle_key = [4u8; 32];
        let crypto = DeviceCrypto::new();
        StoredDevice {
            device_id: Uuid::new_v4(),
            registered: true,
            transparency: Vec::new(),
            pickle_key,
            crypto: crypto.to_pickle(&pickle_key),
            device_identities: vec![(Uuid::new_v4(), crypto.identity_key())],
            peer_devices: vec![(Uuid::new_v4(), vec![Uuid::new_v4()])],
            approved_devices: vec![],
            user_id: user,
            verified: vec![crypto.identity_key()],
            one_time_keys_available: None,
            plaintexts: vec![],
        }
    }

    #[test]
    fn a_stored_identity_is_adopted_only_for_its_own_account() {
        let mut state = signed_in();
        let mine = state.my_id().expect("signed in");
        let before = state.crypto.identity_key();

        assert!(
            state
                .adopt_device(stored_identity(Some(Uuid::new_v4())))
                .is_err(),
            "another account's identity is refused"
        );
        assert_eq!(
            state.crypto.identity_key(),
            before,
            "the current identity is not overwritten"
        );
        assert!(state.device_id.is_none());
        assert!(state.device_identities.is_empty());

        let own = stored_identity(Some(mine));
        let device_id = own.device_id;
        state.adopt_device(own).expect("own identity");
        assert_eq!(state.device_id, Some(device_id));
        assert!(state.keys_loaded);
        assert_eq!(state.persisted_user, Some(mine));
        assert_eq!(state.peer_devices.len(), 1);
    }

    fn match_with(id: Uuid, peer: Uuid) -> MatchSummary {
        MatchSummary {
            id,
            matched_at: chrono::Utc::now(),
            status: "active".into(),
            peer: RevealedProfile {
                user_id: peer,
                display_name: "Bob".into(),
                bio: String::new(),
                avatar_url: None,
                interests: Vec::new(),
            },
        }
    }

    #[test]
    fn an_empty_peer_device_directory_is_not_encryption_ready() {
        let peer = Uuid::new_v4();
        let mut state = signed_in();
        state.peer_devices.insert(peer, Vec::new());

        assert!(
            !state.has_session_with(peer),
            "an empty device set cannot be reported as an established secure session"
        );
        assert!(!state.has_session_with(Uuid::new_v4()));
    }

    #[test]
    fn saving_the_age_range_stores_it_and_closes_the_editor() {
        let mut state = signed_in();
        state.editing_age = true;
        apply(
            &mut state,
            Action::UpdateAgeRange,
            vec![Ok(response(json!({
                "user_id": Uuid::new_v4(),
                "looking_for": [],
                "age_min": 25,
                "age_max": 33,
                "discoverable": true,
                "languages": [],
                "updated_at": chrono::Utc::now(),
            })))],
        );
        assert!(!state.editing_age, "the editor closes after saving");
        let prefs = state
            .profile
            .as_ref()
            .and_then(|profile| profile.preferences.as_ref())
            .expect("preferences stored");
        assert_eq!(prefs.age_min, Some(25));
        assert_eq!(prefs.age_max, Some(33));
    }

    #[test]
    fn successful_unmatch_removes_the_peer_and_closes_the_open_thread() {
        let (peer, conversation, match_id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut state = signed_in();
        state.matches = vec![match_with(match_id, peer)];
        state.conversations = vec![conversation_with(conversation, peer)];
        state.open_conversation = Some(conversation);
        state.messages = vec![peer_message(
            conversation,
            peer,
            Uuid::new_v4(),
            "ciphertext",
        )];

        apply(
            &mut state,
            Action::Unmatch {
                match_id,
                peer_id: peer,
            },
            vec![Ok(response(json!({ "ok": true })))],
        );

        assert!(state.matches.is_empty());
        assert!(state.conversations.is_empty());
        assert!(state.open_conversation.is_none());
        assert!(state.messages.is_empty());
    }

    #[test]
    fn successful_block_removes_the_peer_and_closes_the_open_thread() {
        let (peer, conversation, match_id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut state = signed_in();
        state.matches = vec![match_with(match_id, peer)];
        state.conversations = vec![conversation_with(conversation, peer)];
        state.open_conversation = Some(conversation);
        state.messages = vec![peer_message(
            conversation,
            peer,
            Uuid::new_v4(),
            "ciphertext",
        )];

        apply(
            &mut state,
            Action::BlockUser { peer_id: peer },
            vec![Ok(response(json!({ "ok": true })))],
        );

        assert!(state.matches.is_empty());
        assert!(state.conversations.is_empty());
        assert!(state.open_conversation.is_none());
        assert!(state.messages.is_empty());
    }
}
