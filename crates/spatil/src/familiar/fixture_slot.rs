//! The design's sample data in place of the live services; empty and zero-sized without `design-fixture`.

pub use slot::Fixture;

#[cfg(feature = "design-fixture")]
mod slot {
    use crate::familiar::control::ControlData;

    #[derive(Default)]
    pub struct Fixture(pub Option<ControlData>);

    impl Fixture {
        pub fn is_some(&self) -> bool {
            self.0.is_some()
        }

        pub fn is_none(&self) -> bool {
            self.0.is_none()
        }

        pub fn as_ref(&self) -> Option<&ControlData> {
            self.0.as_ref()
        }

        pub fn as_mut(&mut self) -> Option<&mut ControlData> {
            self.0.as_mut()
        }
    }
}

#[cfg(not(feature = "design-fixture"))]
mod slot {
    use crate::familiar::control::ControlData;

    #[derive(Default)]
    pub struct Fixture(());

    impl Fixture {
        pub fn is_some(&self) -> bool {
            false
        }

        pub fn is_none(&self) -> bool {
            true
        }

        pub fn as_ref(&self) -> Option<&ControlData> {
            None
        }

        pub fn as_mut(&mut self) -> Option<&mut ControlData> {
            None
        }
    }
}
