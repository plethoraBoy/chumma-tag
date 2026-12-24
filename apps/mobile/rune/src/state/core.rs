use super::*;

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
    /// Theme selection, custom themes, persistence and the Theme Studio.
    pub theme: crate::theme::ThemeRuntime,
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

    // Chat UX (options, plan, safety check-in).
    pub show_chat_options: bool,
    pub plan_time: TextEdit,
    pub plan_place: TextEdit,
    pub composing_plan: bool,
    /// Running safety check-ins from the server, one per chat at most.
    pub check_ins: Vec<SafetyCheckIn>,
    /// Trusted contacts nominated by this user.
    pub trusted_contacts: Vec<TrustedContact>,
    /// Fields for adding a trusted contact on the Security Centre.
    pub trusted_name: TextEdit,
    pub trusted_phone: TextEdit,
    /// Report form: the chosen category (contract value) and details.
    pub report_category: String,
    pub report_details: TextEdit,
    /// Whether the Profile tab is editing the user's own details.
    pub editing_profile: bool,

    // Sign-in / onboarding forms.
    /// Dialling code, kept apart from the number so each field is short.
    pub country_code: TextEdit,
    pub phone: TextEdit,
    /// The six OTP boxes; each is its own real input.
    pub otp_digits: [TextEdit; 6],
    /// Seconds left before another code may be requested (0 = ready).
    pub otp_cooldown: f64,
    /// True once the profile service's onboarding flags were merged in.
    /// Until then the app never enters Main, so no mandatory step is skipped.
    pub onboarding_checked: bool,
    pub birthdate: TextEdit,
    pub display_name: TextEdit,
    pub bio: TextEdit,
    pub age_min: TextEdit,
    pub age_max: TextEdit,
    /// Who the user wants to meet, restored from saved preferences.
    pub looking_for: Vec<String>,
    /// Language tags the user speaks (up to six, like the server).
    pub preferred_languages: Vec<String>,
    pub language_input: TextEdit,
    /// Whether the user appears in other people's discovery.
    pub discoverable: bool,
    /// Whether the preferences form was filled from the server once.
    pub preferences_prefilled: bool,
    /// Saved avatar path (server-issued) and a locally picked preview.
    pub avatar_url: Option<String>,
    pub avatar_preview: Option<Image>,
    /// True when the saved avatar should be cleared on the next profile save.
    pub avatar_removed: bool,
    /// Whether the age-range editor is open on Discover.
    pub editing_age: bool,

    // Data.
    pub interests_catalog: Vec<Interest>,
    pub selected_interests: Vec<String>,
    pub discovering: bool,
    pub cards: Vec<EncounterCard>,
    /// The last skipped card while it is still undoable.
    pub pending_skip: Option<PendingSkip>,
    /// Match id of a just-made mutual Tag, shown as a celebration until dismissed.
    pub new_match: Option<Uuid>,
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
            theme: crate::theme::ThemeRuntime::default(),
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
            check_ins: Vec::new(),
            trusted_contacts: Vec::new(),
            trusted_name: TextEdit::new(""),
            trusted_phone: TextEdit::new(""),
            report_category: "harassment".into(),
            report_details: TextEdit::new(""),
            editing_profile: false,
            country_code: TextEdit::new("+1"),
            phone: TextEdit::new(""),
            otp_digits: std::array::from_fn(|_| TextEdit::new("")),
            otp_cooldown: 0.0,
            onboarding_checked: true,
            birthdate: TextEdit::new(""),
            display_name: TextEdit::new(""),
            bio: TextEdit::new(""),
            age_min: TextEdit::new("18"),
            age_max: TextEdit::new("99"),
            looking_for: Vec::new(),
            preferred_languages: Vec::new(),
            language_input: TextEdit::new(""),
            discoverable: true,
            preferences_prefilled: false,
            avatar_url: None,
            avatar_preview: None,
            avatar_removed: false,
            editing_age: false,
            interests_catalog: Vec::new(),
            selected_interests: Vec::new(),
            discovering: false,
            cards: Vec::new(),
            pending_skip: None,
            new_match: None,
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
