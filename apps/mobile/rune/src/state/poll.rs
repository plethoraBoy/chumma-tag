use super::apply::*;
use super::*;

/// Per-frame poll: apply finished network work. Returns true when the tree
/// needs to be rebuilt.
pub fn poll(state: &mut State, dt: f64, _tx: &mut Tx) -> bool {
    let mut changed = false;
    // Tick the OTP resend cooldown so the button re-enables without a timer.
    changed |= state.tick_otp_cooldown(dt);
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
