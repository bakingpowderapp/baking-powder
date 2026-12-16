use std::hash::BuildHasher;

pub const LENGTH: usize = 4;
const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
const SIGNS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

pub fn valid(id: &str) -> bool {
    id.len() == LENGTH && id.bytes().next().is_some_and(|first| first.is_ascii_lowercase()) && id.bytes().all(|sign| sign.is_ascii_lowercase() || sign.is_ascii_digit())
}

fn drawn() -> [u8; LENGTH] {
    let mut bits = std::collections::hash_map::RandomState::new().hash_one(0u8);
    let mut id = [0; LENGTH];
    for (sign, signs) in id.iter_mut().zip(std::iter::once(LETTERS).chain(std::iter::repeat(SIGNS))) {
        *sign = signs[(bits % signs.len() as u64) as usize];
        bits /= signs.len() as u64;
    }
    id
}

pub fn fresh(taken: impl Fn(&str) -> bool) -> String {
    RowId::fresh(|id| taken(id.as_str())).as_str().to_owned()
}

#[derive(Clone, Copy, Default)]
pub struct RowId([u8; LENGTH]);

impl RowId {
    pub const NONE: RowId = RowId([0; LENGTH]);

    pub fn parse(id: &str) -> Option<RowId> {
        valid(id).then(|| {
            let mut signs = [0; LENGTH];
            signs.copy_from_slice(id.as_bytes());
            RowId(signs)
        })
    }

    pub fn fresh(taken: impl Fn(RowId) -> bool) -> RowId {
        std::iter::repeat_with(|| RowId(drawn())).find(|id| !taken(*id)).unwrap_or(RowId::NONE)
    }

    pub fn is_none(self) -> bool {
        self.0 == RowId::NONE.0
    }

    pub fn same(self, other: RowId) -> bool {
        self.0 == other.0
    }

    pub fn as_str(&self) -> &str {
        if self.is_none() { "" } else { std::str::from_utf8(&self.0).unwrap_or_default() }
    }
}

impl PartialEq for RowId {
    fn eq(&self, _: &RowId) -> bool {
        true
    }
}

impl Eq for RowId {}

impl std::fmt::Debug for RowId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RowId({:?})", self.as_str())
    }
}

impl std::fmt::Display for RowId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
