use soroban_sdk::{contracttype, Env};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RefundState {
    Active,
    GracePeriod,
    Cooldown,
    Expired,
}

pub fn determine_refund_state(
    _env: &Env,
    current_time: u64,
    start_time: u64,
    grace_period: u64,
    cooldown: u64,
) -> RefundState {
    let grace_threshold = start_time.saturating_add(grace_period);
    let cooldown_threshold = grace_threshold.saturating_add(cooldown);
    if current_time < start_time {
        RefundState::Active
    } else if current_time < grace_threshold {
        RefundState::GracePeriod
    } else if current_time < cooldown_threshold {
        RefundState::Cooldown
    } else {
        RefundState::Expired
    }
}
