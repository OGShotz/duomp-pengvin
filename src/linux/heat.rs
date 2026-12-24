//! On Windows this goes through all of the game's memory to end a police search at once. That isn't done here, so
//! a search ends the way the game itself ends one.
#[derive(Default)]
pub struct Heat;

impl Heat {
    pub fn clear(&mut self, _: f64) {}
    pub fn run(&mut self, _: f64, _: u8) {}
}
