extern crate alloc;
use super::{storage::Text, Host, Log, Memory, Resources};
use crate::{
    model,
    model::Input,
    runtime::SceneGate,
    scene::{Command, Rect, Refresh, Scene, MAX_TEXT_BYTES},
};
use alloc::boxed::Box;
use core::{
    alloc::Layout,
    cell::{Cell, UnsafeCell},
    ptr,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageResult {
    MessageDismissed,
}
pub struct Message<H: Host> {
    host: H,
    text: Text<H::Memory>,
    style: u8,
    refresh: Refresh,
    presentation: UnsafeCell<[Command; 2]>,
    gate: UnsafeCell<SceneGate>,
    result: Cell<Option<MessageResult>>,
    exited: Cell<bool>,
    dismissed: Cell<bool>,
}
impl<H: Host> Message<H> {
    pub fn try_new(host: H, text: &[u8], style: u8, refresh: Refresh) -> Option<Box<Self>> {
        let out = H::Memory::owner(Layout::new::<Self>()).cast::<Self>();
        if out.is_null() {
            return None;
        }
        let Some(text) = Text::copy(text) else {
            unsafe { alloc::alloc::dealloc(out.cast(), Layout::new::<Self>()) };
            return None;
        };
        unsafe {
            ptr::addr_of_mut!((*out).host).write(host);
            ptr::addr_of_mut!((*out).text).write(text);
            ptr::addr_of_mut!((*out).style).write(style);
            ptr::addr_of_mut!((*out).refresh).write(refresh);
            ptr::addr_of_mut!((*out).presentation).write_bytes(0, 1);
            ptr::addr_of_mut!((*out).gate).write(UnsafeCell::new(SceneGate::default()));
            ptr::addr_of_mut!((*out).result).write(Cell::new(None));
            ptr::addr_of_mut!((*out).exited).write(Cell::new(false));
            ptr::addr_of_mut!((*out).dismissed).write(Cell::new(false));
            Some(Box::from_raw(out))
        }
    }
    pub fn host(&self) -> &H {
        &self.host
    }
    /// Synchronous native onEnter; caller supplies the existing UI_10 font ID.
    pub fn enter(&self, font: i32) -> bool {
        self.host.log(Log::Enter);
        self.exited.set(false);
        let text = self.text.bytes();
        let screen = self.host.layout().screen;
        if text.len() >= MAX_TEXT_BYTES || text.contains(&0) || screen.w <= 0 || screen.h <= 0 {
            self.host.log(Log::MessageBuild);
            return false;
        }
        let commands = self.host.with_metrics(|metrics| {
            let width = metrics.width(font, text, self.style);
            let height = metrics.line_height(font);
            model::message_commands(screen, font, self.style, text.len(), width, height)
        });
        let Ok(commands) = commands else {
            self.host.log(Log::MessageBuild);
            return false;
        };
        let scene = Scene {
            commands: &commands,
            text: self.text.terminated(),
            interactions: &[],
            generation: 0,
            refresh: self.refresh,
        };
        let Some(_painted) = self
            .host
            .paint_message(&scene, &mut Empty, self.presentation.get())
        else {
            self.host.log(Log::Paint);
            unsafe { &mut *self.gate.get() }.reject();
            return false;
        };
        unsafe { &mut *self.gate.get() }.publish(true);
        self.host.refresh(self.refresh);
        true
    }
    pub fn input(&self, _: Input) {}
    pub fn render(&self) {}
    /// Called only by an external transition, before result extraction/destruction.
    pub fn dismiss(&self) {
        if !self.dismissed.get() {
            self.dismissed.set(true);
            self.result.set(Some(MessageResult::MessageDismissed));
        }
    }
    pub fn exit(&self) {
        self.dismiss();
        if !self.exited.get() {
            self.exited.set(true);
            self.host.forget_message(self.presentation.get());
            self.host.log(Log::Exit);
        }
    }
    pub fn take_result(&self) -> Option<MessageResult> {
        self.result.take()
    }
}
struct Empty;
impl Resources for Empty {
    fn valid(&mut self, _: u32, _: u32) -> bool {
        false
    }
    fn paint(&mut self, _: &Command, _: Rect) {}
}
