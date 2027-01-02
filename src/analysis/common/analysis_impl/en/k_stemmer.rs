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
/*
This file was partially derived from the
original CIIR University of Massachusetts Amherst version of KStemmer.java (license for
the original shown below)
 */

/*
Copyright © 2003,
Center for Intelligent Information Retrieval,
University of Massachusetts, Amherst.
All rights reserved.

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
this list of conditions and the following disclaimer in the documentation
and/or other materials provided with the distribution.

3. The names "Center for Intelligent Information Retrieval" and
"University of Massachusetts" must not be used to endorse or promote products
derived from this software without prior written permission. To obtain
permission, contact info@ciir.cs.umass.edu.

THIS SOFTWARE IS PROVIDED BY UNIVERSITY OF MASSACHUSETTS AND OTHER CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDERS OR CONTRIBUTORS BE
LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE
GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.
*/

use crate::core::analysis::char_array_map::CharArrayMap;
use std::sync::LazyLock;

const MAX_WORD_LEN: usize = 50;
#[rustfmt::skip]
const EXCEPTION_WORDS: &[&str] = &[
  "aide",
  "bathe",
  "caste",
  "cute",
  "dame",
  "dime",
  "doge",
  "done",
  "dune",
  "envelope",
  "gage",
  "grille",
  "grippe",
  "lobe",
  "mane",
  "mare",
  "nape",
  "node",
  "pane",
  "pate",
  "plane",
  "pope",
  "programme",
  "quite",
  "ripe",
  "rote",
  "rune",
  "sage",
  "severe",
  "shoppe",
  "sine",
  "slime",
  "snipe",
  "steppe",
  "suite",
  "swinge",
  "tare",
  "tine",
  "tope",
  "tripe",
  "twine"
];

#[rustfmt::skip]
const DIRECT_CONFLATIONS: &[(&str,&str)] = &[
  ("aging", "age"),
  ("going", "go"),
  ("goes", "go"),
  ("lying", "lie"),
  ("using", "use"),
  ("owing", "owe"),
  ("suing", "sue"),
  ("dying", "die"),
  ("tying", "tie"),
  ("vying", "vie"),
  ("aged", "age"),
  ("used", "use"),
  ("vied", "vie"),
  ("cued", "cue"),
  ("died", "die"),
  ("eyed", "eye"),
  ("hued", "hue"),
  ("iced", "ice"),
  ("lied", "lie"),
  ("owed", "owe"),
  ("sued", "sue"),
  ("toed", "toe"),
  ("tied", "tie"),
  ("does", "do"),
  ("doing", "do"),
  ("aeronautical", "aeronautics"),
  ("mathematical", "mathematics"),
  ("political", "politics"),
  ("metaphysical", "metaphysics"),
  ("cylindrical", "cylinder"),
  ("nazism", "nazi"),
  ("ambiguity", "ambiguous"),
  ("barbarity", "barbarous"),
  ("credulity", "credulous"),
  ("generosity", "generous"),
  ("spontaneity", "spontaneous"),
  ("unanimity", "unanimous"),
  ("voracity", "voracious"),
  ("fled", "flee"),
  ("miscarriage", "miscarry")
];

#[rustfmt::skip]
const COUNTRY_NATIONALITY: &[(&str,&str)] = &[
  ("afghan", "afghanistan"),
  ("african", "africa"),
  ("albanian", "albania"),
  ("algerian", "algeria"),
  ("american", "america"),
  ("andorran", "andorra"),
  ("angolan", "angola"),
  ("arabian", "arabia"),
  ("argentine", "argentina"),
  ("armenian", "armenia"),
  ("asian", "asia"),
  ("australian", "australia"),
  ("austrian", "austria"),
  ("azerbaijani", "azerbaijan"),
  ("azeri", "azerbaijan"),
  ("bangladeshi", "bangladesh"),
  ("belgian", "belgium"),
  ("bermudan", "bermuda"),
  ("bolivian", "bolivia"),
  ("bosnian", "bosnia"),
  ("botswanan", "botswana"),
  ("brazilian", "brazil"),
  ("british", "britain"),
  ("bulgarian", "bulgaria"),
  ("burmese", "burma"),
  ("californian", "california"),
  ("cambodian", "cambodia"),
  ("canadian", "canada"),
  ("chadian", "chad"),
  ("chilean", "chile"),
  ("chinese", "china"),
  ("colombian", "colombia"),
  ("croat", "croatia"),
  ("croatian", "croatia"),
  ("cuban", "cuba"),
  ("cypriot", "cyprus"),
  ("czechoslovakian", "czechoslovakia"),
  ("danish", "denmark"),
  ("egyptian", "egypt"),
  ("equadorian", "equador"),
  ("eritrean", "eritrea"),
  ("estonian", "estonia"),
  ("ethiopian", "ethiopia"),
  ("european", "europe"),
  ("fijian", "fiji"),
  ("filipino", "philippines"),
  ("finnish", "finland"),
  ("french", "france"),
  ("gambian", "gambia"),
  ("georgian", "georgia"),
  ("german", "germany"),
  ("ghanian", "ghana"),
  ("greek", "greece"),
  ("grenadan", "grenada"),
  ("guamian", "guam"),
  ("guatemalan", "guatemala"),
  ("guinean", "guinea"),
  ("guyanan", "guyana"),
  ("haitian", "haiti"),
  ("hawaiian", "hawaii"),
  ("holland", "dutch"),
  ("honduran", "honduras"),
  ("hungarian", "hungary"),
  ("icelandic", "iceland"),
  ("indonesian", "indonesia"),
  ("iranian", "iran"),
  ("iraqi", "iraq"),
  ("iraqui", "iraq"),
  ("irish", "ireland"),
  ("israeli", "israel"),
  ("italian", "italy"),
  ("jamaican", "jamaica"),
  ("japanese", "japan"),
  ("jordanian", "jordan"),
  ("kampuchean", "cambodia"),
  ("kenyan", "kenya"),
  ("korean", "korea"),
  ("kuwaiti", "kuwait"),
  ("lankan", "lanka"),
  ("laotian", "laos"),
  ("latvian", "latvia"),
  ("lebanese", "lebanon"),
  ("liberian", "liberia"),
  ("libyan", "libya"),
  ("lithuanian", "lithuania"),
  ("macedonian", "macedonia"),
  ("madagascan", "madagascar"),
  ("malaysian", "malaysia"),
  ("maltese", "malta"),
  ("mauritanian", "mauritania"),
  ("mexican", "mexico"),
  ("micronesian", "micronesia"),
  ("moldovan", "moldova"),
  ("monacan", "monaco"),
  ("mongolian", "mongolia"),
  ("montenegran", "montenegro"),
  ("moroccan", "morocco"),
  ("myanmar", "burma"),
  ("namibian", "namibia"),
  ("nepalese", "nepal"),
  // ("netherlands", "dutch"),
  ("nicaraguan", "nicaragua"),
  ("nigerian", "nigeria"),
  ("norwegian", "norway"),
  ("omani", "oman"),
  ("pakistani", "pakistan"),
  ("panamanian", "panama"),
  ("papuan", "papua"),
  ("paraguayan", "paraguay"),
  ("peruvian", "peru"),
  ("portuguese", "portugal"),
  ("romanian", "romania"),
  ("rumania", "romania"),
  ("rumanian", "romania"),
  ("russian", "russia"),
  ("rwandan", "rwanda"),
  ("samoan", "samoa"),
  ("scottish", "scotland"),
  ("serb", "serbia"),
  ("serbian", "serbia"),
  ("siam", "thailand"),
  ("siamese", "thailand"),
  ("slovakia", "slovak"),
  ("slovakian", "slovak"),
  ("slovenian", "slovenia"),
  ("somali", "somalia"),
  ("somalian", "somalia"),
  ("spanish", "spain"),
  ("swedish", "sweden"),
  ("swiss", "switzerland"),
  ("syrian", "syria"),
  ("taiwanese", "taiwan"),
  ("tanzanian", "tanzania"),
  ("texan", "texas"),
  ("thai", "thailand"),
  ("tunisian", "tunisia"),
  ("turkish", "turkey"),
  ("ugandan", "uganda"),
  ("ukrainian", "ukraine"),
  ("uruguayan", "uruguay"),
  ("uzbek", "uzbekistan"),
  ("venezuelan", "venezuela"),
  ("vietnamese", "viet"),
  ("virginian", "virginia"),
  ("yemeni", "yemen"),
  ("yugoslav", "yugoslavia"),
  ("yugoslavian", "yugoslavia"),
  ("zambian", "zambia"),
  ("zealander", "zealand"),
  ("zimbabwean", "zimbabwe")
];

#[rustfmt::skip]
const SUPPLEMENT_DICT: &[&str] = &[
  "aids",
  "applicator",
  "capacitor",
  "digitize",
  "electromagnet",
  "ellipsoid",
  "exosphere",
  "extensible",
  "ferromagnet",
  "graphics",
  "hydromagnet",
  "polygraph",
  "toroid",
  "superconduct",
  "backscatter",
  "connectionism"
];

#[rustfmt::skip]
const PROPER_NOUNS: &[&str] = &[
  "abrams",
  "achilles",
  "acropolis",
  "adams",
  "agnes",
  "aires",
  "alexander",
  "alexis",
  "alfred",
  "algiers",
  "alps",
  "amadeus",
  "ames",
  "amos",
  "andes",
  "angeles",
  "annapolis",
  "antilles",
  "aquarius",
  "archimedes",
  "arkansas",
  "asher",
  "ashly",
  "athens",
  "atkins",
  "atlantis",
  "avis",
  "bahamas",
  "bangor",
  "barbados",
  "barger",
  "bering",
  "brahms",
  "brandeis",
  "brussels",
  "bruxelles",
  "cairns",
  "camoros",
  "camus",
  "carlos",
  "celts",
  "chalker",
  "charles",
  "cheops",
  "ching",
  "christmas",
  "cocos",
  "collins",
  "columbus",
  "confucius",
  "conners",
  "connolly",
  "copernicus",
  "cramer",
  "cyclops",
  "cygnus",
  "cyprus",
  "dallas",
  "damascus",
  "daniels",
  "davies",
  "davis",
  "decker",
  "denning",
  "dennis",
  "descartes",
  "dickens",
  "doris",
  "douglas",
  "downs",
  "dreyfus",
  "dukakis",
  "dulles",
  "dumfries",
  "ecclesiastes",
  "edwards",
  "emily",
  "erasmus",
  "euphrates",
  "evans",
  "everglades",
  "fairbanks",
  "federales",
  "fisher",
  "fitzsimmons",
  "fleming",
  "forbes",
  "fowler",
  "france",
  "francis",
  "goering",
  "goodling",
  "goths",
  "grenadines",
  "guiness",
  "hades",
  "harding",
  "harris",
  "hastings",
  "hawkes",
  "hawking",
  "hayes",
  "heights",
  "hercules",
  "himalayas",
  "hippocrates",
  "hobbs",
  "holmes",
  "honduras",
  "hopkins",
  "hughes",
  "humphreys",
  "illinois",
  "indianapolis",
  "inverness",
  "iris",
  "iroquois",
  "irving",
  "isaacs",
  "italy",
  "james",
  "jarvis",
  "jeffreys",
  "jesus",
  "jones",
  "josephus",
  "judas",
  "julius",
  "kansas",
  "keynes",
  "kipling",
  "kiwanis",
  "lansing",
  "laos",
  "leeds",
  "levis",
  "leviticus",
  "lewis",
  "louis",
  "maccabees",
  "madras",
  "maimonides",
  "maldive",
  "massachusetts",
  "matthews",
  "mauritius",
  "memphis",
  "mercedes",
  "midas",
  "mingus",
  "minneapolis",
  "mohammed",
  "moines",
  "morris",
  "moses",
  "myers",
  "myknos",
  "nablus",
  "nanjing",
  "nantes",
  "naples",
  "neal",
  "netherlands",
  "nevis",
  "nostradamus",
  "oedipus",
  "olympus",
  "orleans",
  "orly",
  "papas",
  "paris",
  "parker",
  "pauling",
  "peking",
  "pershing",
  "peter",
  "peters",
  "philippines",
  "phineas",
  "pisces",
  "pryor",
  "pythagoras",
  "queens",
  "rabelais",
  "ramses",
  "reynolds",
  "rhesus",
  "rhodes",
  "richards",
  "robins",
  "rodgers",
  "rogers",
  "rubens",
  "sagittarius",
  "seychelles",
  "socrates",
  "texas",
  "thames",
  "thomas",
  "tiberias",
  "tunis",
  "venus",
  "vilnius",
  "wales",
  "warner",
  "wilkins",
  "williams",
  "wyoming",
  "xmas",
  "yonkers",
  "zeus",
  "frances",
  "aarhus",
  "adonis",
  "andrews",
  "angus",
  "antares",
  "aquinas",
  "arcturus",
  "ares",
  "artemis",
  "augustus",
  "ayers",
  "barnabas",
  "barnes",
  "becker",
  "bejing",
  "biggs",
  "billings",
  "boeing",
  "boris",
  "borroughs",
  "briggs",
  "buenos",
  "calais",
  "caracas",
  "cassius",
  "cerberus",
  "ceres",
  "cervantes",
  "chantilly",
  "chartres",
  "chester",
  "connally",
  "conner",
  "coors",
  "cummings",
  "curtis",
  "daedalus",
  "dionysus",
  "dobbs",
  "dolores",
  "edmonds"
];

struct DictEntry {
  exception: bool,
  root: Option<Box<[char]>>,
}
impl DictEntry {
  fn new(root: Option<&str>, is_exception: bool) -> Self {
    Self {
      root: root.map(|s| s.chars().collect()),
      exception: is_exception,
    }
  }
}

static DICT_HT: LazyLock<CharArrayMap<DictEntry>> = LazyLock::new(KStemmer::initialize_dict_hash);

/// Bob Krovetz's KStem algorithm.
/// Copyright 2008, Luicid Imagination, Inc.
/// Copyright 2003, CIIR University of Massachusetts Amherst.
pub(super) struct KStemmer {
  dict_ht: &'static CharArrayMap<DictEntry>,
  // Only lowercase ASCII enters the suffix rules. Keep the original characters
  // beyond the current length so a failed dictionary probe can restore a suffix.
  word: [char; MAX_WORD_LEN + 10],
  len: usize,
  j: isize, // index of the last character of the stem
  k: isize, // index of the last character of the word, or -1 for an empty candidate
  matched_entry: Option<&'static DictEntry>,
  result: Option<&'static [char]>,
}

impl KStemmer {
  fn penult_char(&self) -> char {
    self.char_at(self.k - 1)
  }
  fn is_vowel(&self, index: isize) -> bool {
    !self.is_cons(index)
  }
  fn is_cons(&self, index: isize) -> bool {
    let ch = self.char_at(index);
    if ch == 'a' || ch == 'e' || ch == 'i' || ch == 'o' || ch == 'u' {
      return false;
    }
    if ch != 'y' || index == 0 {
      return true;
    }
    !self.is_cons(index - 1)
  }

  fn initialize_dict_hash() -> CharArrayMap<DictEntry> {
    let mut d = CharArrayMap::new(false);
    // The six sets are fixed at compile time. A duplicate is an error in the bundled dictionary.
    let mut insert = |key: &str, entry: DictEntry, set: usize| {
      let previous = d.put_str(key, entry);
      assert!(
        previous.is_none(),
        "Warning: Entry [{key}] already in dictionary {set}"
      );
    };
    for &word in EXCEPTION_WORDS {
      insert(word, DictEntry::new(Some(word), true), 1);
    }
    for &(key, root) in DIRECT_CONFLATIONS {
      insert(key, DictEntry::new(Some(root), false), 2);
    }
    for &(key, root) in COUNTRY_NATIONALITY {
      insert(key, DictEntry::new(Some(root), false), 3);
    }
    for array in [
      super::k_stem_data1::DATA,
      super::k_stem_data2::DATA,
      super::k_stem_data3::DATA,
      super::k_stem_data4::DATA,
      super::k_stem_data5::DATA,
      super::k_stem_data6::DATA,
      super::k_stem_data7::DATA,
      super::k_stem_data8::DATA,
    ] {
      for &word in array {
        insert(word, DictEntry::new(None, false), 4);
      }
    }
    for &word in SUPPLEMENT_DICT {
      insert(word, DictEntry::new(None, false), 5);
    }
    for &word in PROPER_NOUNS {
      insert(word, DictEntry::new(None, false), 6);
    }
    d
  }

  fn is_alpha(ch: char) -> bool {
    ch.is_ascii_lowercase()
  }
  fn stem_length(&self) -> isize {
    self.j + 1
  }
  fn ends_in(&mut self, s: &[char]) -> bool {
    if s.len() as isize > self.k {
      return false;
    }
    let r = self.len - s.len();
    // A failed comparison still leaves j at the end of the word.
    self.j = self.k;
    if self.word[r..self.len] != *s {
      return false;
    }
    self.j = r as isize - 1;
    true
  }

  fn ends_in2(&mut self, a: char, b: char) -> bool {
    if 2 > self.k {
      return false;
    }
    if self.char_at(self.k - 1) == a && self.char_at(self.k) == b {
      self.j = self.k - 2;
      return true;
    }
    false
  }
  fn ends_in3(&mut self, a: char, b: char, c: char) -> bool {
    if 3 > self.k {
      return false;
    }
    if self.char_at(self.k - 2) == a && self.char_at(self.k - 1) == b && self.char_at(self.k) == c {
      self.j = self.k - 3;
      return true;
    }
    false
  }
  fn ends_in4(&mut self, a: char, b: char, c: char, d: char) -> bool {
    if 4 > self.k {
      return false;
    }
    if self.char_at(self.k - 3) == a
      && self.char_at(self.k - 2) == b
      && self.char_at(self.k - 1) == c
      && self.char_at(self.k) == d
    {
      self.j = self.k - 4;
      return true;
    }
    false
  }
  fn word_in_dict(&mut self) -> Option<&'static DictEntry> {
    if self.matched_entry.is_some() {
      return self.matched_entry;
    }
    let e = self.dict_ht.get(&self.word, 0, self.len);
    if e.is_some_and(|entry| !entry.exception) {
      self.matched_entry = e;
    }
    e
  }

  // Try removing just the s first. Keep the e in calories, but avoid crosses -> crosse.
  fn plural(&mut self) {
    if self.char_at(self.k) == 's' {
      if self.ends_in3('i', 'e', 's') {
        self.set_length(self.j + 3);
        self.k -= 1;
        if self.lookup() {
          return;
        }
        self.k += 1;
        self.write('s');
        self.set_suffix("y");
        self.lookup();
      } else if self.ends_in2('e', 's') {
        self.set_length(self.j + 2);
        self.k -= 1;
        let try_e =
          self.j > 0 && !((self.char_at(self.j) == 's') && (self.char_at(self.j - 1) == 's'));
        if try_e && self.lookup() {
          return;
        }
        self.set_length(self.j + 1);
        self.k -= 1;
        if self.lookup() {
          return;
        }
        self.write('e');
        self.k += 1;
        if !try_e {
          self.lookup();
        }
      } else if self.len > 3 && self.penult_char() != 's' && !self.ends_in3('o', 'u', 's') {
        self.set_length(self.k);
        self.k -= 1;
        self.lookup();
      }
    }
  }
  fn set_suffix(&mut self, s: &str) {
    self.set_suff(s, s.len())
  }
  fn set_suff(&mut self, s: &str, len: usize) {
    self.set_length(self.j + 1);
    self.append(&s[..len]);
    self.k = self.j + len as isize;
  }
  fn lookup(&mut self) -> bool {
    self.matched_entry = self.dict_ht.get(&self.word, 0, self.len);
    self.matched_entry.is_some()
  }

  // Leave words shorter than five letters to direct mappings (fled must not become fl).
  fn past_tense(&mut self) {
    if self.len <= 4 {
      return;
    }
    if self.ends_in3('i', 'e', 'd') {
      self.set_length(self.j + 3);
      self.k -= 1;
      if self.lookup() {
        return;
      }
      self.k += 1;
      self.write('d');
      self.set_suffix("y");
      self.lookup();
      return;
    }
    // A vowel in the stem avoids stemming acronyms.
    if self.ends_in2('e', 'd') && self.vowel_in_stem() {
      self.set_length(self.j + 2);
      self.k = self.j + 1;
      let entry = self.word_in_dict();
      if entry.is_some_and(|e| !e.exception) {
        return;
      }
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      if self.double_c(self.k) {
        self.set_length(self.k);
        self.k -= 1;
        if self.lookup() {
          return;
        }
        self.write(self.char_at(self.k));
        self.k += 1;
        self.lookup();
        return;
      }
      // Restore the original -ed for words beginning with un-.
      if self.char_at(0) == 'u' && self.char_at(1) == 'n' {
        self.write('e');
        self.write('d');
        self.k += 2;
        return;
      }
      self.set_length(self.j + 1);
      self.write('e');
      self.k = self.j + 1;
    }
  }
  fn double_c(&self, i: isize) -> bool {
    if i < 1 {
      return false;
    }
    if self.char_at(i) != self.char_at(i - 1) {
      return false;
    }
    self.is_cons(i)
  }
  fn vowel_in_stem(&self) -> bool {
    for i in 0..self.stem_length() {
      if self.is_vowel(i) {
        return true;
      }
    }
    false
  }

  // Handle short words by direct mapping. A vowel in the stem avoids stripping acronyms.
  fn aspect(&mut self) {
    if self.len <= 5 {
      return;
    }
    if self.ends_in3('i', 'n', 'g') && self.vowel_in_stem() {
      self.set_char_at(self.j + 1, 'e');
      self.set_length(self.j + 2);
      self.k = self.j + 1;
      let entry = self.word_in_dict();
      if entry.is_some_and(|e| !e.exception) {
        return;
      }
      self.set_length(self.k);
      self.k -= 1;
      if self.lookup() {
        return;
      }
      if self.double_c(self.k) {
        self.k -= 1;
        self.set_length(self.k + 1);
        if self.lookup() {
          return;
        }
        self.write(self.char_at(self.k));
        self.k += 1;
        self.lookup();
        return;
      }
      // Do not add an e after two consonants.
      if self.j > 0 && self.is_cons(self.j) && self.is_cons(self.j - 1) {
        self.k = self.j;
        self.set_length(self.k + 1);
        return;
      }
      self.set_length(self.j + 1);
      self.write('e');
      self.k = self.j + 1;
    }
  }

  // Try removing -ity, then adding an e, before testing the productive endings.
  fn ity_endings(&mut self) {
    let old_k = self.k;
    if self.ends_in3('i', 't', 'y') {
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      self.write('e');
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_char_at(self.j + 1, 'i');
      self.append("ty");
      self.k = old_k;
      if self.j > 0 && self.char_at(self.j - 1) == 'i' && self.char_at(self.j) == 'l' {
        self.set_length(self.j - 1);
        self.append("le");
        self.k = self.j;
        self.lookup();
        return;
      }
      if self.j > 0 && self.char_at(self.j - 1) == 'i' && self.char_at(self.j) == 'v' {
        self.set_length(self.j + 1);
        self.write('e');
        self.k = self.j + 1;
        self.lookup();
        return;
      }
      if self.j > 0 && self.char_at(self.j - 1) == 'a' && self.char_at(self.j) == 'l' {
        self.set_length(self.j + 1);
        self.k = self.j;
        self.lookup();
        return;
      }
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.k = self.j;
    }
  }

  // Try replacing -ence or -ance by e, then removing it entirely.
  fn nce_endings(&mut self) {
    let old_k = self.k;
    if self.ends_in3('n', 'c', 'e') {
      let word_char = self.char_at(self.j);
      if !(word_char == 'e' || word_char == 'a') {
        return;
      }
      self.set_length(self.j);
      self.write('e');
      self.k = self.j;
      if self.lookup() {
        return;
      }
      self.set_length(self.j);
      self.k = self.j - 1;
      if self.lookup() {
        return;
      }
      self.write(word_char);
      self.append("nce");
      self.k = old_k;
    }
  }

  // Remove -ness and restore a final i to y.
  fn ness_endings(&mut self) {
    if self.ends_in4('n', 'e', 's', 's') {
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.char_at(self.j) == 'i' {
        self.set_char_at(self.j, 'y');
      }
      self.lookup();
    }
  }

  // The -ism ending is very productive, so remove it even without a dictionary hit.
  fn ism_endings(&mut self) {
    if self.ends_in3('i', 's', 'm') {
      self.set_length(self.j + 1);
      self.k = self.j;
      self.lookup();
    }
  }

  // Remove -ment only if the result is in the dictionary.
  fn ment_endings(&mut self) {
    let old_k = self.k;
    if self.ends_in4('m', 'e', 'n', 't') {
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      self.append("ment");
      self.k = old_k;
    }
  }

  // Try the bare stem, a single final consonant, and the stem with an e.
  fn ize_endings(&mut self) {
    let old_k = self.k;
    if self.ends_in3('i', 'z', 'e') {
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      self.write('i');
      if self.double_c(self.j) {
        self.set_length(self.j);
        self.k = self.j - 1;
        if self.lookup() {
          return;
        }
        self.write(self.char_at(self.j - 1));
      }
      self.set_length(self.j + 1);
      self.write('e');
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.append("ize");
      self.k = old_k;
    }
  }

  // Try -nt, then fall back to -nce.
  fn ncy_endings(&mut self) {
    if self.ends_in3('n', 'c', 'y') {
      if !(self.char_at(self.j) == 'e' || self.char_at(self.j) == 'a') {
        return;
      }
      self.set_char_at(self.j + 2, 't');
      self.set_length(self.j + 3);
      self.k = self.j + 2;
      if self.lookup() {
        return;
      }
      self.set_char_at(self.j + 2, 'c');
      self.write('e');
      self.k = self.j + 3;
      self.lookup();
    }
  }

  // For -able and -ible, try dropping a doubled consonant before adding -e or -ate.
  fn ble_endings(&mut self) {
    let old_k = self.k;
    if self.ends_in3('b', 'l', 'e') {
      if !(self.char_at(self.j) == 'a' || self.char_at(self.j) == 'i') {
        return;
      }
      let word_char = self.char_at(self.j);
      self.set_length(self.j);
      self.k = self.j - 1;
      if self.lookup() {
        return;
      }
      if self.double_c(self.k) {
        self.set_length(self.k);
        self.k -= 1;
        if self.lookup() {
          return;
        }
        self.k += 1;
        self.write(self.char_at(self.k - 1));
      }
      self.set_length(self.j);
      self.write('e');
      self.k = self.j;
      if self.lookup() {
        return;
      }
      self.set_length(self.j);
      self.append("ate");
      self.k = self.j + 2;
      if self.lookup() {
        return;
      }
      self.set_length(self.j);
      self.write(word_char);
      self.append("ble");
      self.k = old_k;
    }
  }

  // Try expanding -ic to -ical before trying -y, -e or the bare stem.
  fn ic_endings(&mut self) {
    if self.ends_in2('i', 'c') {
      self.set_length(self.j + 3);
      self.append("al");
      self.k = self.j + 4;
      if self.lookup() {
        return;
      }
      self.set_char_at(self.j + 1, 'y');
      self.set_length(self.j + 2);
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_char_at(self.j + 1, 'e');
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      self.append("ic");
      self.k = self.j + 2;
    }
  }
  const IZATION: &[char] = &['i', 'z', 'a', 't', 'i', 'o', 'n'];
  const ITION: &[char] = &['i', 't', 'i', 'o', 'n'];
  const ATION: &[char] = &['a', 't', 'i', 'o', 'n'];
  const ICATION: &[char] = &['i', 'c', 'a', 't', 'i', 'o', 'n'];

  // The order matters. Try -ation before -ication and plain -ion last.
  fn ion_endings(&mut self) {
    let old_k = self.k;
    if !self.ends_in3('i', 'o', 'n') {
      return;
    }
    if self.ends_in(Self::IZATION) {
      self.set_length(self.j + 3);
      self.write('e');
      self.k = self.j + 3;
      self.lookup();
      return;
    }
    if self.ends_in(Self::ITION) {
      self.set_length(self.j + 1);
      self.write('e');
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.append("ition");
      self.k = old_k;
    } else if self.ends_in(Self::ATION) {
      self.set_length(self.j + 3);
      self.write('e');
      self.k = self.j + 3;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.write('e');
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.append("ation");
      self.k = old_k;
    }
    if self.ends_in(Self::ICATION) {
      self.set_length(self.j + 1);
      self.write('y');
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.append("ication");
      self.k = old_k;
    }
    {
      self.j = self.k - 3;
      self.set_length(self.j + 1);
      self.write('e');
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.append("ion");
      self.k = old_k;
    }
  }

  // Remember whether the original ending was -er or -or for restoration.
  fn er_and_or_endings(&mut self) {
    let old_k = self.k;
    if self.char_at(self.k) != 'r' {
      return;
    }
    if self.ends_in4('i', 'z', 'e', 'r') {
      self.set_length(self.j + 4);
      self.k = self.j + 3;
      self.lookup();
      return;
    }
    if self.ends_in2('e', 'r') || self.ends_in2('o', 'r') {
      let word_char = self.char_at(self.j + 1);
      if self.double_c(self.j) {
        self.set_length(self.j);
        self.k = self.j - 1;
        if self.lookup() {
          return;
        }
        self.write(self.char_at(self.j - 1));
      }
      if self.char_at(self.j) == 'i' {
        self.set_char_at(self.j, 'y');
        self.set_length(self.j + 1);
        self.k = self.j;
        if self.lookup() {
          return;
        }
        self.set_char_at(self.j, 'i');
        self.write('e');
      }
      if self.char_at(self.j) == 'e' {
        self.set_length(self.j);
        self.k = self.j - 1;
        if self.lookup() {
          return;
        }
        self.write('e');
      }
      self.set_length(self.j + 2);
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      self.write('e');
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.write(word_char);
      self.write('r');
      self.k = old_k;
    }
  }

  // Try converting -ly to -le, then try removing -ly.
  fn ly_endings(&mut self) {
    let old_k = self.k;
    if self.ends_in2('l', 'y') {
      self.set_char_at(self.j + 2, 'e');
      if self.lookup() {
        return;
      }
      self.set_char_at(self.j + 2, 'y');
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      if self.j > 0 && self.char_at(self.j - 1) == 'a' && self.char_at(self.j) == 'l' {
        return;
      }
      self.append("ly");
      self.k = old_k;
      if self.j > 0 && self.char_at(self.j - 1) == 'a' && self.char_at(self.j) == 'b' {
        self.set_char_at(self.j + 2, 'e');
        self.k = self.j + 2;
        return;
      }
      if self.char_at(self.j) == 'i' {
        self.set_length(self.j);
        self.write('y');
        self.k = self.j;
        if self.lookup() {
          return;
        }
        self.set_length(self.j);
        self.append("ily");
        self.k = old_k;
      }
      self.set_length(self.j + 1);
      self.k = self.j;
    }
  }

  // Try removing -al, then adding -e or -um. The default for -ical is -ic.
  fn al_endings(&mut self) {
    let old_k = self.k;
    if self.len < 4 {
      return;
    }
    if self.ends_in2('a', 'l') {
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      if self.double_c(self.j) {
        self.set_length(self.j);
        self.k = self.j - 1;
        if self.lookup() {
          return;
        }
        self.write(self.char_at(self.j - 1));
      }
      self.set_length(self.j + 1);
      self.write('e');
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.append("um");
      self.k = self.j + 2;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.append("al");
      self.k = old_k;
      if self.j > 0 && self.char_at(self.j - 1) == 'i' && self.char_at(self.j) == 'c' {
        self.set_length(self.j - 1);
        self.k = self.j - 2;
        if self.lookup() {
          return;
        }
        self.set_length(self.j - 1);
        self.write('y');
        self.k = self.j - 1;
        if self.lookup() {
          return;
        }
        self.set_length(self.j - 1);
        self.append("ic");
        self.k = self.j;
        self.lookup();
        return;
      }
      if self.char_at(self.j) == 'i' {
        self.set_length(self.j);
        self.k = self.j - 1;
        if self.lookup() {
          return;
        }
        self.append("ial");
        self.k = old_k;
        self.lookup();
      }
    }
  }

  // Try removing -ive or changing it to -e before trying -ative and -ion.
  fn ive_endings(&mut self) {
    let old_k = self.k;
    if self.ends_in3('i', 'v', 'e') {
      self.set_length(self.j + 1);
      self.k = self.j;
      if self.lookup() {
        return;
      }
      self.write('e');
      self.k = self.j + 1;
      if self.lookup() {
        return;
      }
      self.set_length(self.j + 1);
      self.append("ive");
      if self.j > 0 && self.char_at(self.j - 1) == 'a' && self.char_at(self.j) == 't' {
        self.set_char_at(self.j - 1, 'e');
        self.set_length(self.j);
        self.k = self.j - 1;
        if self.lookup() {
          return;
        }
        self.set_length(self.j - 1);
        if self.lookup() {
          return;
        }
        self.append("ative");
        self.k = old_k;
      }
      self.set_char_at(self.j + 2, 'o');
      self.set_char_at(self.j + 3, 'n');
      if self.lookup() {
        return;
      }
      self.set_char_at(self.j + 2, 'v');
      self.set_char_at(self.j + 3, 'e');
      self.k = old_k;
    }
  }

  pub(super) fn new() -> Self {
    Self {
      dict_ht: &DICT_HT,
      word: ['\0'; MAX_WORD_LEN + 10],
      len: 0,
      j: 0,
      k: 0,
      matched_entry: None,
      result: None,
    }
  }

  #[allow(dead_code)]
  fn stem_str<'a>(&mut self, term: &'a str) -> std::borrow::Cow<'a, str> {
    let mut chars = ['\0'; MAX_WORD_LEN];
    let mut len = 0;
    for c in term.chars() {
      if len == MAX_WORD_LEN {
        return std::borrow::Cow::Borrowed(term);
      }
      chars[len] = c;
      len += 1;
    }
    if !self.stem(&chars, len) {
      return std::borrow::Cow::Borrowed(term);
    }
    std::borrow::Cow::Owned(self.as_string())
  }

  fn as_string(&self) -> String {
    self.as_char_sequence().iter().collect()
  }

  pub(super) fn as_char_sequence(&self) -> &[char] {
    self
      .get_string()
      .unwrap_or_else(|| &self.get_chars()[..self.get_length()])
  }
  fn get_string(&self) -> Option<&'static [char]> {
    self.result
  }
  fn get_chars(&self) -> &[char] {
    &self.word
  }
  fn get_length(&self) -> usize {
    self.len
  }

  fn matched(&self) -> bool {
    self.matched_entry.is_some()
  }

  pub(super) fn stem(&mut self, term: &[char], len: usize) -> bool {
    self.result = None;
    self.k = len as isize - 1;
    if self.k <= 1 || self.k >= MAX_WORD_LEN as isize - 1 {
      return false;
    }
    if let Some(entry) = self.dict_ht.get(term, 0, len) {
      if let Some(root) = entry.root.as_deref() {
        self.result = Some(root);
        return true;
      }
      return false;
    }
    self.len = 0;
    // Lowercasing must be performed by an earlier filter.
    for &ch in &term[..len] {
      if !Self::is_alpha(ch) {
        return false;
      }
      self.write(ch);
    }
    self.matched_entry = None;
    // A single pass. Stop at the first recognized word.
    'rules: {
      self.plural();
      if self.matched() {
        break 'rules;
      }
      self.past_tense();
      if self.matched() {
        break 'rules;
      }
      self.aspect();
      if self.matched() {
        break 'rules;
      }
      self.ity_endings();
      if self.matched() {
        break 'rules;
      }
      self.ness_endings();
      if self.matched() {
        break 'rules;
      }
      self.ion_endings();
      if self.matched() {
        break 'rules;
      }
      self.er_and_or_endings();
      if self.matched() {
        break 'rules;
      }
      self.ly_endings();
      if self.matched() {
        break 'rules;
      }
      self.al_endings();
      if self.matched() {
        break 'rules;
      }
      self.word_in_dict();
      self.ive_endings();
      if self.matched() {
        break 'rules;
      }
      self.ize_endings();
      if self.matched() {
        break 'rules;
      }
      self.ment_endings();
      if self.matched() {
        break 'rules;
      }
      self.ble_endings();
      if self.matched() {
        break 'rules;
      }
      self.ism_endings();
      if self.matched() {
        break 'rules;
      }
      self.ic_endings();
      if self.matched() {
        break 'rules;
      }
      self.ncy_endings();
      if self.matched() {
        break 'rules;
      }
      self.nce_endings();
      self.matched();
    }
    // Direct mappings include Italian -> Italy and Italians -> Italy.
    if let Some(entry) = self.matched_entry {
      self.result = entry.root.as_deref();
    }
    // No root means that the current word is the stem.
    true
  }

  fn char_at(&self, i: isize) -> char {
    self.word[i as usize]
  }
  fn set_char_at(&mut self, i: isize, ch: char) {
    self.word[i as usize] = ch;
  }
  fn set_length(&mut self, len: isize) {
    self.len = len as usize;
  }
  fn write(&mut self, ch: char) {
    self.word[self.len] = ch;
    self.len += 1;
  }
  fn append(&mut self, s: &str) {
    debug_assert!(s.is_ascii());
    for ch in s.bytes() {
      self.write(char::from(ch));
    }
  }
}
