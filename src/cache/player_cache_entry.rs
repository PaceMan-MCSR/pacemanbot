use crate::cache::Split;

#[derive(Clone, Default)]
pub struct PlayerCacheEntry {
    pub first_structure: u8,
    pub second_structure: u8,
    pub blind: u8,
    pub eye_spy: u8,
    pub end_enter: u8,
    pub finish: Option<u8>,
}

impl PlayerCacheEntry {
    pub fn get(&self, split: &Split) -> Option<u8> {
        match split {
            Split::FirstStructure => Some(self.first_structure),
            Split::SecondStructure => Some(self.second_structure),
            Split::Blind => Some(self.blind),
            Split::EyeSpy => Some(self.eye_spy),
            Split::EndEnter => Some(self.end_enter),
        }
    }
}
