//! The parent module of the live replay.rs and cuts.rs.
use crate::app::{self, abi as wire};
use std::{
    cell::{Cell, UnsafeCell},
    ffi::c_void,
    ptr,
};
use xp_ui::{
    scene::{Command, Interaction, Refresh, Scene},
    xtc,
};
#[path = "cuts.rs"]
mod cuts;
#[path = "replay.rs"]
mod replay;

#[repr(C, align(8))]
struct Bank([Interaction; 32]);
struct Hits(UnsafeCell<Bank>);
impl Hits {
    fn get(&self) -> *mut [Interaction; 32] {
        self.0.get().cast()
    }
}
pub struct Chapters;
pub struct Frame {
    owner: *const Chapters,
    label: unsafe extern "C" fn(&Chapters, u32) -> *const u8,
    shown: Cell<*mut replay::Shown>,
    commands: UnsafeCell<[Command; 78]>,
    hits: [Hits; 2],
}

impl Chapters {
    fn publish(&self) {
        // The bank with the last receipt is free here.
        assert!(crate::forgotten());
        crate::note("publish");
    }
    /// Row 3 has no name and shows a translated label.
    fn named(&self, handle: u32) -> bool {
        handle != 3
    }
    unsafe extern "C" fn label(&self, handle: u32) -> *const u8 {
        // The labels are the C texts of the names.
        static TEXTS: [&std::ffi::CStr; 8] = [
            c"The first chapter",
            c"Second",
            c"Unnamed for now",
            c"Fourth chapter!",
            c"End",
            c"Select a chapter",
            c"Back",
            c"Changed",
        ];
        let index = match handle {
            2 if crate::fails("label") => return ptr::null(),
            2 if crate::fails("changed") => 7,
            1..=5 => handle as usize - 1,
            xtc::TITLE => 5,
            xtc::FOOTER => 6,
            _ => return ptr::null(),
        };
        TEXTS[index].as_ptr().cast()
    }
}
impl Frame {
    pub fn new(owner: &Chapters) -> Box<Self> {
        Box::new(Self {
            owner,
            label: Chapters::label,
            shown: Cell::new(ptr::null_mut()),
            commands: UnsafeCell::new([Command::default(); 78]),
            hits: std::array::from_fn(|_| {
                Hits(UnsafeCell::new(Bank([Interaction::default(); 32])))
            }),
        })
    }
    pub fn bank(&self, index: usize) -> *mut [Interaction; 32] {
        self.hits[index].get()
    }
    /// The six commands of the last list.
    pub fn saved(&self) -> &[Command] {
        unsafe { &(&*self.commands.get())[..6] }
    }
    pub unsafe fn leave(&self) {
        self.forget();
    }
    /// Take the saved cuts, write the new commands, then present them.
    pub unsafe fn draw(&self, list: &[Command], bank: usize) -> bool {
        let mut cuts = cuts::Cuts::new();
        self.take_cuts(&mut cuts);
        // Input still reads the other bank, so the view may write only this one.
        self.bank(bank).write([Interaction::default(); 32]);
        let arena = &mut *self.commands.get();
        arena[..list.len()].copy_from_slice(list);
        let scene = Scene {
            commands: &(&*self.commands.get())[..list.len()],
            text: &[],
            interactions: &[],
            refresh: Refresh::Fast,
            generation: 1,
        };
        Chapters.present(self, &scene, bank, &mut cuts)
    }
}
