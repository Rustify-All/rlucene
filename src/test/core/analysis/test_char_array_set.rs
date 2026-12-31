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
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::util::error::lucene_error::Result;

#[allow(dead_code)]
struct TestCharArraySet;
static TEST_STOP_WORDS: &[&str] = &[
  "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "if", "in", "into", "is", "it",
  "no", "not", "of", "on", "or", "such", "that", "the", "their", "then", "there", "these", "they",
  "this", "to", "was", "will", "with",
];
#[test]
fn test_rehash() -> Result<()> {
  let mut cas = CharArraySet::new(true);
  for stop_word in TEST_STOP_WORDS {
    cas.add_str(stop_word);
  }
  assert_eq!(TEST_STOP_WORDS.len(), cas.size());
  for test_stop_word in TEST_STOP_WORDS {
    assert!(cas.contains_key_str(test_stop_word));
  }
  Ok(())
}

#[test]
fn test_non_zero_offset() -> Result<()> {
  let words = ["Hello", "World", "this", "is", "a", "test"];
  let findme = ['x', 't', 'h', 'i', 's', 'y'];
  let mut set = CharArraySet::new(true);
  set.add_all(words);
  assert!(set.contains_key(&findme, 1, 4));
  assert!(set.contains_key_str("this"));

  // Lucene repeats these lookups on an unmodifiable view. The Rust lookups
  // already borrow the set immutably. A separate view is not implemented.
  Ok(())
}

#[test]
fn test_object_contains() -> Result<()> {
  let mut set = CharArraySet::new(true);
  let val = 1;
  set.add_any(&val);
  assert!(set.contains_key_any(&val));
  assert!(set.contains_key_str("1"));
  let chars = ['1'];
  assert!(set.contains_key(chars.as_slice(), 0, 1));

  // Lucene repeats these lookups on an unmodifiable view. The Rust lookups
  // already borrow the set immutably. A separate view is not implemented.
  Ok(())
}
#[test]
fn test_clear() {
  let mut set = CharArraySet::new(true);
  set.add_all(TEST_STOP_WORDS);
  assert_eq!(TEST_STOP_WORDS.len(), set.size(), "Not all words added");
  set.clear();
  assert_eq!(0, set.size(), "not empty after clear");
  for w in TEST_STOP_WORDS {
    assert!(!set.contains_key_str(w));
  }
  set.add_all(TEST_STOP_WORDS);
  assert_eq!(
    TEST_STOP_WORDS.len(),
    set.size(),
    "Not all words added after re-adding"
  );
  for w in TEST_STOP_WORDS {
    assert!(set.contains_key_str(w));
  }
}

#[test]
fn test_modify_on_unmodifiable() -> Result<()> {
  // Placeholder for Lucene's attempts to mutate an unmodifiable view.
  // TODO: If such a view is added, test each operation independently.
  // Since Lucene 3.1 the removal test uses a CharArraySet for membership
  // checks. A set of strings would miss the iterator's character-array keys,
  // so the test would never attempt removal.
  Ok(())
}

#[test]
fn test_unmodifiable_set() -> Result<()> {
  // TODO: Exercise read-only sets once supported. The borrowed input
  // already requires a valid reference.
  Ok(())
}

#[test]
fn test_supplementary_chars() {
  let missing = "Term {term} is missing in the set";
  let false_pos = "Term {term} is in the set but shouldn't";
  // Case-sensitive code points outside the BMP. See
  // http://unicode.org/cldr/utility/list-unicodeset.jsp?a=[[%3ACase_Sensitive%3DTrue%3A]%26[^[\u0000-\uFFFF]]]&esc=on
  let upper_arr = ["Abc\u{1041C}", "\u{1041C}\u{1041C}CDE", "A\u{1041C}B"];
  let lower_arr = ["abc\u{10444}", "\u{10444}\u{10444}cde", "a\u{10444}b"];

  let mut set = CharArraySet::new(true);
  set.add_all(TEST_STOP_WORDS);
  for u in upper_arr {
    set.add_str(u);
  }
  for i in 0..upper_arr.len() {
    assert!(
      set.contains_key_str(upper_arr[i]),
      "{}",
      missing.replace("{term}", upper_arr[i])
    );
    assert!(
      set.contains_key_str(lower_arr[i]),
      "{}",
      missing.replace("{term}", lower_arr[i])
    );
  }

  let mut set = CharArraySet::new(false);
  set.add_all(TEST_STOP_WORDS);
  for u in &upper_arr {
    set.add_str(u);
  }
  for i in 0..upper_arr.len() {
    assert!(
      set.contains_key_str(upper_arr[i]),
      "{}",
      missing.replace("{term}", upper_arr[i])
    );
    assert!(
      !set.contains_key_str(lower_arr[i]),
      "{}",
      false_pos.replace("{term}", lower_arr[i])
    );
  }
}
#[test]
#[ignore = "Java-only: Rust strings cannot contain isolated UTF-16 surrogate code units"]
fn test_single_high_surrogate() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

#[test]
fn test_copy_char_array_set_bw_compat() {
  let mut set_ignore_case = CharArraySet::new(true);
  let mut set_case_sensitive = CharArraySet::new(false);

  let stopwords_upper: Vec<String> = TEST_STOP_WORDS
    .iter()
    .map(|stop_word| stop_word.to_uppercase())
    .collect();
  set_ignore_case.add_all(TEST_STOP_WORDS);
  set_ignore_case.add_any(&1);
  set_case_sensitive.add_all(TEST_STOP_WORDS);
  set_case_sensitive.add_any(&1);

  let mut copy = set_ignore_case.clone();
  let copy_case_sens = set_case_sensitive.clone();

  assert_eq!(set_ignore_case.size(), copy.size());
  assert_eq!(set_case_sensitive.size(), copy.size());

  assert!(
    TEST_STOP_WORDS
      .iter()
      .all(|stop_word| copy.contains_key_str(stop_word))
  );
  assert!(
    stopwords_upper
      .iter()
      .all(|stop_word| copy.contains_key_str(stop_word))
  );
  assert!(
    TEST_STOP_WORDS
      .iter()
      .all(|stop_word| copy_case_sens.contains_key_str(stop_word))
  );
  for stop_word in &stopwords_upper {
    assert!(!copy_case_sens.contains_key_str(stop_word));
  }
  // test adding terms to the copy
  let new_words: Vec<String> = TEST_STOP_WORDS
    .iter()
    .map(|stop_word| format!("{stop_word}_1"))
    .collect();
  copy.add_all(&new_words);

  assert!(
    TEST_STOP_WORDS
      .iter()
      .all(|stop_word| copy.contains_key_str(stop_word))
  );
  assert!(
    stopwords_upper
      .iter()
      .all(|stop_word| copy.contains_key_str(stop_word))
  );
  assert!(
    new_words
      .iter()
      .all(|new_word| copy.contains_key_str(new_word))
  );
  // new added terms are not in the source set
  for new_word in &new_words {
    assert!(!set_ignore_case.contains_key_str(new_word));
    assert!(!set_case_sensitive.contains_key_str(new_word));
  }
}

/// Tests copying a `CharArraySet` source.
#[test]
fn test_copy_char_array_set() {
  let mut set_ignore_case = CharArraySet::new(true);
  let mut set_case_sensitive = CharArraySet::new(false);

  let stopwords_upper: Vec<String> = TEST_STOP_WORDS
    .iter()
    .map(|stop_word| stop_word.to_uppercase())
    .collect();
  set_ignore_case.add_all(TEST_STOP_WORDS);
  set_ignore_case.add_any(&1);
  set_case_sensitive.add_all(TEST_STOP_WORDS);
  set_case_sensitive.add_any(&1);

  let mut copy = set_ignore_case.clone();
  let copy_case_sens = set_case_sensitive.clone();

  assert_eq!(set_ignore_case.size(), copy.size());
  assert_eq!(set_case_sensitive.size(), copy.size());

  assert!(
    TEST_STOP_WORDS
      .iter()
      .all(|stop_word| copy.contains_key_str(stop_word))
  );
  assert!(
    stopwords_upper
      .iter()
      .all(|stop_word| copy.contains_key_str(stop_word))
  );
  assert!(
    TEST_STOP_WORDS
      .iter()
      .all(|stop_word| copy_case_sens.contains_key_str(stop_word))
  );
  for stop_word in &stopwords_upper {
    assert!(!copy_case_sens.contains_key_str(stop_word));
  }
  // test adding terms to the copy
  let new_words: Vec<String> = TEST_STOP_WORDS
    .iter()
    .map(|stop_word| format!("{stop_word}_1"))
    .collect();
  copy.add_all(&new_words);

  assert!(
    TEST_STOP_WORDS
      .iter()
      .all(|stop_word| copy.contains_key_str(stop_word))
  );
  assert!(
    stopwords_upper
      .iter()
      .all(|stop_word| copy.contains_key_str(stop_word))
  );
  assert!(
    new_words
      .iter()
      .all(|new_word| copy.contains_key_str(new_word))
  );
  // new added terms are not in the source set
  for new_word in &new_words {
    assert!(!set_ignore_case.contains_key_str(new_word));
    assert!(!set_case_sensitive.contains_key_str(new_word));
  }
}

/// Tests copying from a standard-library set.
/// The original test checks that additions to the copy leave the source unchanged.
#[test]
fn test_copy_jdk_set() -> Result<()> {
  let source: std::collections::HashSet<&str> = TEST_STOP_WORDS.iter().copied().collect();
  let mut copy = CharArraySet::new(false);
  copy.add_all(&source);
  assert_eq!(source.len(), copy.size());
  for &word in TEST_STOP_WORDS {
    assert!(copy.contains_key_str(word));
    assert!(!copy.contains_key_str(&word.to_uppercase()));
  }
  let extra: Vec<_> = TEST_STOP_WORDS
    .iter()
    .map(|word| format!("{word}_1"))
    .collect();
  copy.add_all(&extra);
  for (&word, added) in TEST_STOP_WORDS.iter().zip(&extra) {
    assert!(copy.contains_key_str(word));
    assert!(copy.contains_key_str(added));
    assert!(!source.contains(added.as_str()));
  }
  Ok(())
}

/// Tests the shared `EMPTY_SET` case; [`CharArraySet::empty_set`] returns an owned value.
#[test]
#[ignore = "Java-only: Rust exposes an owned empty value instead of Java's shared EMPTY_SET singleton"]
fn test_copy_empty_set() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

/// Smoke-tests the empty set, which is an owned value in Rust.
#[test]
fn test_empty_set() {
  let empty_set = CharArraySet::empty_set();
  assert_eq!(0, empty_set.size());

  for stop_word in TEST_STOP_WORDS {
    assert!(!empty_set.contains_key_str(stop_word));
  }
  assert!(!empty_set.contains_key_str("foo"));
  assert!(!empty_set.contains_key_any(&"foo"));
  let foo = ['f', 'o', 'o'];
  assert!(!empty_set.contains_key(&foo, 0, 3));
}

// The borrowed key in the membership check cannot be absent.
#[test]
#[ignore = "Java-only: Rust references cannot represent Java null arguments"]
fn test_contains_with_null() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

#[test]
fn test_to_string() {
  let mut set = CharArraySet::new(false);
  set.add_str("test");
  assert_eq!("[test]", set.to_string());
  set.add_str("test2");
  assert!(set.to_string().contains(", "));
}
