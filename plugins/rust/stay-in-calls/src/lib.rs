//! Stay In Calls: the client doesn't hang up a DM call the user is alone
//! in after a few minutes, and doesn't move the user to a server's AFK
//! channel for being idle.
//!
//! The behaviour is the host's `disable-call-idle` tweak. The plugin turns it on
//! while it runs and resets it when it stops, so turning the plugin off
//! gives the client its timers back.

use rekindle_sdk::prelude::*;

const TWEAK: &str = "disable-call-idle";

struct StayInCalls;

impl Plugin for StayInCalls {
    fn activate(_granted: &Granted) -> Result<Self, String> {
        match tweaks::set(TWEAK, "true") {
            Ok(()) => info!("call idle timers off"),
            Err(e) => {
                warn!("the disable-call-idle tweak isn't available on this client build: {e:?}");
            }
        }
        Ok(StayInCalls)
    }

    fn deactivate(&mut self) {
        tweaks::reset(TWEAK);
    }
}

rekindle_sdk::plugin!(StayInCalls);
