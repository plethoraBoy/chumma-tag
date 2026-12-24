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

/// Same limit the profile service enforces on avatars.
const MAX_AVATAR_BYTES: usize = 2 * 1024 * 1024;

/// How long a skipped card stays undoable before its decision is sent.
const UNDO_WINDOW_SECONDS: f64 = 5.0;

/// How long the OTP screen waits before another code may be requested.
const RESEND_COOLDOWN_SECONDS: f64 = 30.0;

/// Past this horizontal travel (points), releasing a dragged card decides it.
pub const SWIPE_COMMIT_POINTS: f32 = 64.0;

/// Serializes credential-store writes and drops stale ones: a slow older save
/// must never overwrite the newer state that finished first.
static SAVE_LOCK: Mutex<()> = Mutex::new(());
static SAVE_LATEST: AtomicU64 = AtomicU64::new(0);

mod account;
mod apply;
mod chat;
mod core;
mod device;
mod discovery;
mod media;
mod poll;
mod safety;
#[cfg(test)]
mod tests;
mod theme;
mod types;
mod util;

// Shared names for the submodules (glob imports are never unused).
use types::*;
use util::*;

pub use core::State;
pub use poll::poll;
pub use types::{Action, DownloadItem, PendingSkip, PersistResult, Screen, Session, Tab};
pub use util::{api_error_message, is_http_url};
