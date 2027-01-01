//! The notification agents. Each is turned on under Settings > Notifications.

use super::{Kind, Payload};
use crate::state::AppRef;

pub async fn send_all(_app: &AppRef, _kind: Kind, _payload: &Payload) {}
