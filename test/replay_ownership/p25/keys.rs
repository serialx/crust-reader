    /// One key row stands for the keyboard of xp-ui.
    pub mod keyboard {
        pub struct PaintKey;
        pub mod owner {
            use super::super::scene::{Command, Kind, Rect, Refresh, Scene};
            use super::PaintKey;
            pub trait Resources {
                fn valid(&self, handle: u32, generation: u32) -> bool;
                fn paint(&mut self, command: &Command, clip: Rect);
            }
            pub trait KeyPainter {
                fn draw_chrome(&self, command: &Command, clip: Rect, title: &[u8]);
                fn draw_key(&self, command: &Command, key: &PaintKey, layout: u8, symbols: bool, abc: bool);
                fn draw_text(&self, command: &Command, clip: Rect, text: &[u8]);
            }
            pub struct KeyboardImage<M> {
                pub typed: &'static [u8],
                pub memory: M,
            }
            /// The keys of a scene, live or from an image.
            pub struct Keys<'a, P>(pub &'a P);
            impl<P: KeyPainter> Resources for Keys<'_, P> {
                fn valid(&self, handle: u32, generation: u32) -> bool {
                    handle <= 2 && generation == 1
                }
                fn paint(&mut self, command: &Command, clip: Rect) {
                    self.0.draw_key(command, &PaintKey, 0, false, false);
                    self.0.draw_text(command, clip, b"q\0");
                }
            }
            impl<M> KeyboardImage<M> {
                pub fn rebuild<R>(
                    &self,
                    _: &(),
                    _: &(),
                    painter: &impl KeyPainter,
                    use_scene: impl FnOnce(&Scene<'_>, &[u8], &mut dyn Resources) -> R,
                ) -> Option<R> {
                    let commands = commands(self.typed.len());
                    let scene = Scene {
                        commands: &commands,
                        text: self.typed,
                        interactions: &[],
                        generation: 1,
                        refresh: Refresh::Fast,
                    };
                    Some(use_scene(&scene, b"Name\0", &mut Keys(painter)))
                }
            }
            pub fn commands(typed: usize) -> [Command; 4] {
                let command = |kind: Kind, resource| Command {
                    kind: kind as u8,
                    resource,
                    generation: 1,
                    ..Command::default()
                };
                let mut text = command(Kind::Text, 0);
                text.text_len = typed as u16;
                [command(Kind::Clear, 0), command(Kind::Bitmap, 1), text, command(Kind::Bitmap, 2)]
            }
        }
    }
