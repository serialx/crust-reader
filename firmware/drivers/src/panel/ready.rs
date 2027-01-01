//! EpdBus.cpp:334-363,369-439,467-537. Wait for the working edge only
//! when the controller has a delayed BUSY assertion.
#[derive(PartialEq, Eq, Debug)]
pub struct Plan {
    pub active_high: bool,
    pub settle: u32,
    pub assertion: u32,
    pub timeout: u32,
}
impl Plan {
    pub fn new(refresh: bool, polarity: u8, tag: u8) -> Self {
        let mut plan = Self {
            active_high: polarity == 0,
            settle: u32::from(matches!(polarity, 3 | 4)),
            assertion: if polarity == 1 { 100 } else { 0 },
            timeout: 30_000,
        };
        if refresh && polarity != 3 {
            plan.assertion = 20;
            plan.settle = 0;
        }
        if matches!(tag, 57..=59) {
            (plan.assertion, plan.timeout) = if tag == 58 { (1200, 3000) } else { (150, 1000) };
        }
        plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn polarity_and_missing_edge_deadlines_follow_epd_bus() {
        assert_eq!(
            Plan::new(true, 0, 63),
            Plan {
                active_high: true,
                settle: 0,
                assertion: 20,
                timeout: 30_000
            }
        );
        assert_eq!(
            Plan::new(false, 1, 58),
            Plan {
                active_high: false,
                settle: 0,
                assertion: 1200,
                timeout: 3000
            }
        );
        assert_eq!(Plan::new(false, 1, 59).timeout, 1000);
        assert_eq!(Plan::new(true, 3, 125).settle, 1);
        assert_eq!(Plan::new(false, 4, 90).assertion, 0);
        assert_eq!(Plan::new(true, 4, 95).assertion, 20);
    }
}
