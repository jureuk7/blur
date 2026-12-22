// SPDX-License-Identifier: GPL-2.0-or-later
//! This is local filter activity, not an audit of the user's complete OBS mix.
#[path = "../../plugin/src/bus.rs"]
#[allow(dead_code)]
mod bus;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

#[tauri::command]
pub(super) fn live_status() -> Value {
    let mut filters = Vec::new();
    if let Some(channel) = bus::Channel::open(false) {
        let now = bus::now();
        for slot in channel.page() {
            let Some(x) = bus::Status::decode(slot.load(Ordering::Acquire), now) else {
                continue;
            };
            let state = match x.state {
                bus::ACTIVE if x.rate == 48000 => "active",
                bus::IDLE => "idle",
                bus::DISABLED => "disabled",
                bus::MUTED => "muted",
                bus::FORMAT => "format",
                bus::FAULT => "fault",
                _ => continue,
            };
            filters.push(
                json!({"state":state,"rate":x.rate,"level":x.level as f32/31.0,
                                "personal":x.personal,"texture":x.texture}),
            );
        }
    }
    json!({"filters":filters})
}
