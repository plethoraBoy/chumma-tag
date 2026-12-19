//! Authentication and authorization primitives shared by every service:
//! access-token issuance and verification (local HS256 in development,
//! Supabase-compatible JWKS in production), OTP and password hashing, admin
//! TOTP MFA, and the auth middleware/extractors.

pub mod extract;
pub mod internal;
pub mod jwt;
pub mod otp;
pub mod password;
pub mod supabase;
pub mod totp;

pub use extract::{check_session, require_auth, AuthUser};
pub use internal::{require_internal, InternalCaller};
pub use jwt::TokenService;
pub use otp::{generate_otp, hash_otp, verify_otp};
pub use password::{hash_password, verify_password};
