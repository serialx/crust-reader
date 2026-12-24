//! The few types that the kept screens name.
#[derive(Clone, Copy)]
pub struct Command(pub u32);
pub mod home {
    #[derive(Clone, Copy, Default)]
    pub struct HomeState {
        pub books: u8,
        pub grid: bool,
    }
    pub mod activity {
        pub enum Geometry {
            Unpublished,
        }
    }
}
pub mod reader_chrome {
    #[derive(Clone, Copy)]
    pub struct ListModel(pub u32);
    pub mod list {
        pub struct Theme(pub u32);
        #[repr(u8)]
        pub enum Screen {
            Chapters,
            Menu,
            End = 4,
        }
    }
}
