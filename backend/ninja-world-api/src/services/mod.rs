pub mod stamina;

pub use stamina::{
    deduct_stamina, recalculate_stamina, seconds_until_next_stamina, STAMINA_REGEN_INTERVAL_SECS,
};
