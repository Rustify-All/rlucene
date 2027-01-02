/*
 * Licensed to the Apache Software Foundation (ASF) under one or more
 * contributor license agreements.  See the NOTICE file distributed with
 * this work for additional information regarding copyright ownership.
 * The ASF licenses this file to You under the Apache License, Version 2.0
 * (the "License"); you may not use this file except in compliance with
 * the License.  You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
use std::fmt;

/// Reduces lowercase English words to stems using the algorithm in M. F. Porter, *An algorithm
/// for suffix stripping*, Program 14(3), 130–137 (1980).
///
/// Use [`Self::stem_str`] for a string or [`Self::stem_range`] for a token buffer. To build a
/// word incrementally, call [`Self::reset`], append characters with [`Self::add`], then call
/// [`Self::stem`]. Read the result with [`Self::get_result_buffer`] or format the stemmer as a
/// string.
pub struct PorterStemmer {
  // The vector length is the input/result length (i). The last indices j and k
  // are inclusive and can be -1 for an empty stem or word.
  b: Vec<char>,
  j: isize,
  k: isize,
  k0: isize,
  dirty: bool,
}

const INITIAL_SIZE: usize = 50;

impl Default for PorterStemmer {
  fn default() -> Self {
    Self::new()
  }
}

impl PorterStemmer {
  /// Creates an empty stemmer with a reusable word buffer.
  pub fn new() -> Self {
    Self {
      b: Vec::with_capacity(INITIAL_SIZE),
      j: 0,
      k: 0,
      k0: 0,
      dirty: false,
    }
  }

  /// Clears the current word and change flag, retaining the allocation for the next word.
  pub fn reset(&mut self) {
    self.b.clear();
    self.dirty = false;
  }

  /// Append one character to the word to be stemmed.
  pub fn add(&mut self, ch: char) {
    self.b.push(ch);
  }
}

impl fmt::Display for PorterStemmer {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    use std::fmt::Write;
    for &ch in &self.b {
      f.write_char(ch)?;
    }
    Ok(())
  }
}

impl PorterStemmer {
  /// Number of Rust `char` values in the current result, including any prefix retained by
  /// [`Self::stem_from`].
  pub fn get_result_length(&self) -> usize {
    self.b.len()
  }

  /// Borrow the result until the next change to the stemmer.
  pub fn get_result_buffer(&self) -> &[char] {
    &self.b
  }

  // Classify consonants in the current word. Initial `y` is a consonant. Each later `y` takes the
  // opposite classification from the previous letter.
  fn cons(&self, mut i: isize) -> bool {
    let mut invert = false;
    let consonant = loop {
      let ch = self.b[i as usize];
      if ch == 'a' || ch == 'e' || ch == 'i' || ch == 'o' || ch == 'u' {
        break false;
      }
      if ch == 'y' {
        if i == self.k0 {
          break true;
        }
        // Evaluate !cons(i - 1) iteratively for long runs of y.
        invert = !invert;
        i -= 1;
        continue;
      }
      break true;
    };
    consonant ^ invert
  }

  // Porter's measure m counts vowel runs followed by consonant runs between k0 and j. Ignore an
  // initial consonant run and a final vowel run.
  fn m(&self) -> usize {
    let mut n = 0;
    let mut i = self.k0;
    loop {
      if i > self.j {
        return n;
      }
      if !self.cons(i) {
        break;
      }
      i += 1;
    }
    i += 1;
    loop {
      loop {
        if i > self.j {
          return n;
        }
        if self.cons(i) {
          break;
        }
        i += 1;
      }
      i += 1;
      n += 1;
      loop {
        if i > self.j {
          return n;
        }
        if !self.cons(i) {
          break;
        }
        i += 1;
      }
      i += 1;
    }
  }

  // Whether k0 through j contains a vowel.
  fn vowelinstem(&self) -> bool {
    for i in self.k0..=self.j {
      if !self.cons(i) {
        return true;
      }
    }
    false
  }

  // Whether j and j-1 form a double consonant.
  fn doublec(&self, j: isize) -> bool {
    if j < self.k0 + 1 {
      return false;
    }
    let ch = self.b[j as usize];
    // A surrogate pair cannot be a pair of identical code units.
    if ch != self.b[(j - 1) as usize] || ch.len_utf16() > 1 {
      return false;
    }
    self.cons(j)
  }

  // A short stem ending in consonant, vowel, consonant may regain a silent `e`, as in `cav`.
  // Final `w`, `x` and `y` are excluded.
  fn cvc(&self, i: isize) -> bool {
    if i < self.k0 + 2 || !self.cons(i) || self.cons(i - 1) || !self.cons(i - 2) {
      return false;
    }
    let ch = self.b[i as usize];
    // A supplementary final character contributes two consonant code units.
    !(ch == 'w' || ch == 'x' || ch == 'y' || ch.len_utf16() > 1)
  }

  // On a match, leave j on the last character before the suffix. A failed alternative must leave
  // the previous boundary intact.
  fn ends(&mut self, s: &str) -> bool {
    debug_assert!(s.is_ascii());
    let l = s.len() as isize;
    let o = self.k - l + 1;
    if o < self.k0 {
      return false;
    }
    for (i, ch) in s.bytes().enumerate() {
      if self.b[o as usize + i] != char::from(ch) {
        return false;
      }
    }
    self.j = self.k - l;
    true
  }

  // Replace j+1 through k and adjust the last index of the word.
  fn setto(&mut self, s: &str) {
    debug_assert!(s.is_ascii());
    let l = s.len() as isize;
    let o = (self.j + 1) as usize;
    for (i, ch) in s.bytes().enumerate() {
      self.b[o + i] = char::from(ch);
    }
    self.k = self.j + l;
    self.dirty = true;
  }

  // Apply a suffix replacement only if the stem contains a vowel followed by a consonant.
  fn r(&mut self, s: &str) {
    if self.m() > 0 {
      self.setto(s);
    }
  }

  // Reduce plurals (`caresses` to `caress`, `ponies` to `poni`) and handle `-eed`, `-ed` and
  // `-ing`.
  fn step1(&mut self) {
    if self.b[self.k as usize] == 's' {
      if self.ends("sses") {
        self.k -= 2;
      } else if self.ends("ies") {
        self.setto("i");
      } else if self.b[(self.k - 1) as usize] != 's' {
        self.k -= 1;
      }
    }
    if self.ends("eed") {
      if self.m() > 0 {
        self.k -= 1;
      }
    } else if (self.ends("ed") || self.ends("ing")) && self.vowelinstem() {
      // After removing `-ed` or `-ing`, repair the ending. Restore a silent `e` or undo doubling
      // except for `ll`, `ss` and `zz`.
      self.k = self.j;
      if self.ends("at") {
        self.setto("ate");
      } else if self.ends("bl") {
        self.setto("ble");
      } else if self.ends("iz") {
        self.setto("ize");
      } else if self.doublec(self.k) {
        let ch = self.b[self.k as usize];
        self.k -= 1;
        if ch == 'l' || ch == 's' || ch == 'z' {
          self.k += 1;
        }
      } else if self.m() == 1 && self.cvc(self.k) {
        self.setto("e");
      }
    }
  }

  // Change a terminal y to i when there is another vowel in the stem.
  fn step2(&mut self) {
    if self.ends("y") && self.vowelinstem() {
      self.b[self.k as usize] = 'i';
      self.dirty = true;
    }
  }

  // Reduce compound suffixes such as `-ization` to `-ize` when the remaining stem has positive
  // measure.
  fn step3(&mut self) {
    // A previous step may have left only one letter, with no penultimate character to dispatch
    // on.
    if self.k == self.k0 {
      return;
    }
    let ch = self.b[(self.k - 1) as usize];
    if ch == 'a' {
      if self.ends("ational") {
        self.r("ate");
      } else if self.ends("tional") {
        self.r("tion");
      }
    } else if ch == 'c' {
      if self.ends("enci") {
        self.r("ence");
      } else if self.ends("anci") {
        self.r("ance");
      }
    } else if ch == 'e' {
      if self.ends("izer") {
        self.r("ize");
      }
    } else if ch == 'l' {
      if self.ends("bli") {
        self.r("ble");
      } else if self.ends("alli") {
        self.r("al");
      } else if self.ends("entli") {
        self.r("ent");
      } else if self.ends("eli") {
        self.r("e");
      } else if self.ends("ousli") {
        self.r("ous");
      }
    } else if ch == 'o' {
      if self.ends("ization") {
        self.r("ize");
        return;
      }
      if self.ends("ation") {
        self.r("ate");
        return;
      }
      if self.ends("ator") {
        self.r("ate");
      }
    } else if ch == 's' {
      if self.ends("alism") {
        self.r("al");
      } else if self.ends("iveness") {
        self.r("ive");
      } else if self.ends("fulness") {
        self.r("ful");
      } else if self.ends("ousness") {
        self.r("ous");
      }
    } else if ch == 't' {
      if self.ends("aliti") {
        self.r("al");
      } else if self.ends("iviti") {
        self.r("ive");
      } else if self.ends("biliti") {
        self.r("ble");
      }
    } else if ch == 'g' && self.ends("logi") {
      self.r("log");
    }
  }

  // Handle -ic-, -ful and -ness with the same strategy as step 3.
  fn step4(&mut self) {
    let ch = self.b[self.k as usize];
    if ch == 'e' {
      if self.ends("icate") {
        self.r("ic");
      } else if self.ends("ative") {
        self.r("");
      } else if self.ends("alize") {
        self.r("al");
      }
    } else if ch == 'i' {
      if self.ends("iciti") {
        self.r("ic");
      }
    } else if ch == 'l' {
      if self.ends("ical") {
        self.r("ic");
      } else if self.ends("ful") {
        self.r("");
      }
    } else if ch == 's' && self.ends("ness") {
      self.r("");
    }
  }

  // Remove a recognized suffix only when the remaining stem has measure greater than one.
  fn step5(&mut self) {
    // The preceding replacements may have reduced the word to a single character.
    if self.k == self.k0 {
      return;
    }
    let ch = self.b[(self.k - 1) as usize];
    if ch == 'a' {
      if !self.ends("al") {
        return;
      }
    } else if ch == 'c' {
      if !self.ends("ance") && !self.ends("ence") {
        return;
      }
    } else if ch == 'e' {
      if !self.ends("er") {
        return;
      }
    } else if ch == 'i' {
      if !self.ends("ic") {
        return;
      }
    } else if ch == 'l' {
      if !self.ends("able") && !self.ends("ible") {
        return;
      }
    } else if ch == 'n' {
      // Try -ement and -ment before -ent, as in element.
      if !self.ends("ant") && !self.ends("ement") && !self.ends("ment") && !self.ends("ent") {
        return;
      }
    } else if ch == 'o' {
      // Only strip `-ion` after `s` or `t`. A match at buffer index zero leaves j at -1.
      let ion = self.ends("ion")
        && self.j >= 0
        && (self.b[self.j as usize] == 's' || self.b[self.j as usize] == 't');
      if !ion && !self.ends("ou") {
        return;
      }
    } else if ch == 's' {
      if !self.ends("ism") {
        return;
      }
    } else if ch == 't' {
      if !self.ends("ate") && !self.ends("iti") {
        return;
      }
    } else if ch == 'u' {
      if !self.ends("ous") {
        return;
      }
    } else if ch == 'v' {
      if !self.ends("ive") {
        return;
      }
    } else if ch == 'z' {
      if !self.ends("ize") {
        return;
      }
    } else {
      return;
    }
    if self.m() > 1 {
      self.k = self.j;
    }
  }

  // Drop a final `e` when m exceeds one, or at m = 1 unless the remaining stem has a short
  // consonant-vowel-consonant ending. Reduce final `ll` only when m exceeds one.
  fn step6(&mut self) {
    self.j = self.k;
    if self.b[self.k as usize] == 'e' {
      let a = self.m();
      if a > 1 || a == 1 && !self.cvc(self.k - 1) {
        self.k -= 1;
      }
    }
    if self.b[self.k as usize] == 'l' && self.doublec(self.k) && self.m() > 1 {
      self.k -= 1;
    }
  }

  /// Stem a string, borrowing the original when it is unchanged.
  pub fn stem_str<'a>(&mut self, s: &'a str) -> std::borrow::Cow<'a, str> {
    self.reset();
    self.b.extend(s.chars());
    if self.stem() {
      std::borrow::Cow::Owned(self.to_string())
    } else {
      std::borrow::Cow::Borrowed(s)
    }
  }

  /// Stems the whole slice. Returns whether the result differs from the input.
  pub fn stem_word(&mut self, word: &[char]) -> bool {
    self.stem_with_len(word, word.len())
  }

  /// Stems `word_len` characters starting at `offset` and reports whether they changed. Both
  /// indices count Rust `char` values. The range must fit in `word_buffer`. Read the stem with
  /// [`Self::get_result_buffer`].
  pub fn stem_range(&mut self, word_buffer: &[char], offset: usize, word_len: usize) -> bool {
    self.reset();
    self
      .b
      .extend_from_slice(&word_buffer[offset..offset + word_len]);
    self.stem_from(0)
  }

  /// Stems the first `word_len` characters of `word` and reports whether they changed.
  pub fn stem_with_len(&mut self, word: &[char], word_len: usize) -> bool {
    self.stem_range(word, 0, word_len)
  }

  /// Stems the word built with [`Self::add`]. Returns whether stemming changed it. Call
  /// [`Self::reset`] before building another word.
  pub fn stem(&mut self) -> bool {
    self.stem_from(0)
  }

  /// Stems the part of the buffer beginning at character index `i0` and retains the prefix in the
  /// result. An index past the end leaves an empty suffix to process.
  pub fn stem_from(&mut self, i0: usize) -> bool {
    let i = self.b.len() as isize;
    self.k = i - 1;
    self.k0 = i0.min(self.b.len()) as isize;
    // A two-character word can still have three UTF-16 units, for example "😀s".
    if self.k > self.k0 + 1
      || self.k == self.k0 + 1 && self.b[i0..].iter().any(|ch| ch.len_utf16() > 1)
    {
      self.step1();
      self.step2();
      self.step3();
      self.step4();
      self.step5();
      self.step6();
    }
    // Removing letters alone also marks the word as changed.
    if i != self.k + 1 {
      self.dirty = true;
    }
    self.b.truncate((self.k + 1) as usize);
    self.dirty
  }
}
