//! What the game's side and the sound's side of the voice chat tell each other.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Talk {
    #[default]
    No,
    Yes,
    /// Whenever somebody speaks.
    Open,
}

#[derive(Clone, Debug, PartialEq)]
pub enum To {
    Talk(Talk),
    /// A frame of player `.0`, its number, and what is in it.
    Frame(u8, u32, Vec<u8>),
    /// How loud player `.0` is on the left and on the right.
    Loud(u8, [f32; 2]),
}

#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Frame(Vec<u8>),
    /// How loud the microphone is, 0 to 1: some ten times a second while it is open.
    Level(f32),
    /// The microphone or the speakers can't be used.
    NoMic,
    NoSpeakers,
}
