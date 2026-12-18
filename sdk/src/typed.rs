use std::ops::Deref;

const BLINK_SECONDS: f32 = 0.5;

#[derive(Clone, Default)]
pub struct Typed {
    text: String,
    blink: f32,
}

impl Typed {
    pub fn new(text: String) -> Typed {
        Typed { text, blink: 0.0 }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn push(&mut self, c: char) {
        self.text.push(c);
        self.show_caret();
    }

    pub fn pop(&mut self) -> Option<char> {
        let popped = self.text.pop();
        if popped.is_some() {
            self.show_caret();
        }
        popped
    }

    pub fn caret(&self) -> bool {
        self.blink < BLINK_SECONDS
    }

    pub fn show_caret(&mut self) {
        self.blink = 0.0;
    }

    pub fn tick(&mut self, seconds: f32) -> bool {
        let shown = self.caret();
        self.blink = (self.blink + seconds) % (2.0 * BLINK_SECONDS);
        self.caret() != shown
    }
}

impl Deref for Typed {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}
