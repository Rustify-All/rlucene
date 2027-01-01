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
use crate::analysis::common::analysis_impl::email::uax29_url_email_tokenizer::{
  EMAIL, MAX_TOKEN_LENGTH_LIMIT, TOKEN_TYPES, UAX29URLEmailTokenizer, URL,
};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to6, assert_analyzes_to7, assert_analyzes_to9, assert_token_stream_contents12,
  check_one_term, check_random_data, new_attribute_factory,
};
use crate::test_framework::core::analysis::standard::{
  emoji_tokenization_test_unicode_12_1::EmojiTokenizationTestUnicode_12_1,
  word_break_test_unicode_12_1_0::WordBreakTestUnicode_12_1_0,
};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use rand::RngExt;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestUAX29URLEmailTokenizer;

/// Exposes the tokenizer directly so the assertions see its original case, offsets and types.
#[derive(Default)]
struct TokenizerAnalyzer {
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for TokenizerAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let tokenizer = UAX29URLEmailTokenizer::with_att(new_attribute_factory()?);
    Ok(TokenStreamComponents::new(tokenizer, None))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(TokenizerAnalyzer);

/// Extracts only URLs for comparison with the expected URL lists.
#[derive(Default)]
struct URLAnalyzer {
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for URLAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let mut tokenizer = UAX29URLEmailTokenizer::with_att(new_attribute_factory()?);
    // Use the largest supported window to keep long fixture URLs intact.
    tokenizer.set_max_token_length(MAX_TOKEN_LENGTH_LIMIT)?;
    let filter = URLFilter {
      base: TokenFilterBase::new(tokenizer),
    };
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filter)),
      None,
    ))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(URLAnalyzer);
/// Passes through only tokens whose type is `<URL>`.
struct URLFilter {
  base: TokenFilterBase<UAX29URLEmailTokenizer>,
}
impl TokenStream for URLFilter {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    while self.base.input.increment_token()? {
      if self.base.input.get_attribute_source().type_()? == TOKEN_TYPES[URL as usize] {
        return Ok(true);
      }
    }
    Ok(false)
  }
  fn get_attribute_source(&self) -> &Attributes {
    self.base.input.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.input.get_attribute_source_mut()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}
impl TokenFilter for URLFilter {}
impl Closeable for URLFilter {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

/// Extracts email addresses from the mixed-text fixture at the default token length.
#[derive(Default)]
struct EmailAnalyzer {
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for EmailAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let tokenizer = UAX29URLEmailTokenizer::with_att(new_attribute_factory()?);

    let filter = EmailFilter {
      base: TokenFilterBase::new(tokenizer),
    };
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filter)),
      None,
    ))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(EmailAnalyzer);
/// Passes through only tokens whose type is `<EMAIL>`.
struct EmailFilter {
  base: TokenFilterBase<UAX29URLEmailTokenizer>,
}
impl TokenStream for EmailFilter {
  type Attrs = Attributes;
  fn increment_token(&mut self) -> Result<bool> {
    while self.base.input.increment_token()? {
      if self.base.input.get_attribute_source().type_()? == TOKEN_TYPES[EMAIL as usize] {
        return Ok(true);
      }
    }
    Ok(false)
  }
  fn get_attribute_source(&self) -> &Attributes {
    self.base.input.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.input.get_attribute_source_mut()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}
impl TokenFilter for EmailFilter {}
impl Closeable for EmailFilter {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

// LUCENE-5440 covers slow scans of long potential email local parts with no `@`.
#[cfg_attr(not(feature = "nightly"), ignore)]
#[test]
fn test_long_email_atom_text() -> Result<()> {
  // Draw from the characters matched by the email grammar before `@`.
  let email_atom_chars =
    b"!#$%&'*+,-./0123456789=?ABCDEFGHIJKLMNOPQRSTUVWXYZ^_`abcdefghijklmnopqrstuvwxyz{|}~";
  let mut rng = random();
  let n = rng.random_range(100 * 1024..=3 * 1024 * 1024);
  let text: String = (0..n)
    .map(|_| email_atom_chars[rng.random_range(0..email_atom_chars.len())] as char)
    .collect();
  let mut ts = UAX29URLEmailTokenizer::new()?;
  // Scan the same input twice, first at the default limit and then with a random window size.
  for i in 0..2 {
    let mut count = 0;
    if i == 1 {
      ts.set_max_token_length(rng.random_range(200..=8192))?;
    }
    ts.set_reader(text.as_str().into())?;
    ts.reset()?;
    while ts.increment_token()? {
      count += 1;
    }
    ts.end()?;
    ts.close()?;
    assert!(count > 0);
  }
  Ok(())
}

// The first word follows enough whitespace to force several refills.
#[test]
fn test_huge_doc() -> Result<()> {
  let input = format!("{}testing 1234", " ".repeat(4094));
  let mut tokenizer = UAX29URLEmailTokenizer::with_att(new_attribute_factory()?);
  tokenizer.set_reader(input.into())?;
  assert_token_stream_contents12(&mut tokenizer, &["testing", "1234"])?;

  Ok(())
}

#[test]
fn test_armenian() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "Վիքիպեդիայի 13 միլիոն հոդվածները (4,600` հայերեն վիքիպեդիայում) գրվել են կամավորների կողմից ու համարյա բոլոր հոդվածները կարող է խմբագրել ցանկաց մարդ ով կարող է բացել Վիքիպեդիայի կայքը։",
    &[
      "Վիքիպեդիայի",
      "13",
      "միլիոն",
      "հոդվածները",
      "4,600",
      "հայերեն",
      "վիքիպեդիայում",
      "գրվել",
      "են",
      "կամավորների",
      "կողմից",
      "ու",
      "համարյա",
      "բոլոր",
      "հոդվածները",
      "կարող",
      "է",
      "խմբագրել",
      "ցանկաց",
      "մարդ",
      "ով",
      "կարող",
      "է",
      "բացել",
      "Վիքիպեդիայի",
      "կայքը",
    ],
  )?;

  a.close()
}

#[test]
fn test_amharic() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "ዊኪፔድያ የባለ ብዙ ቋንቋ የተሟላ ትክክለኛና ነጻ መዝገበ ዕውቀት (ኢንሳይክሎፒዲያ) ነው። ማንኛውም",
    &[
      "ዊኪፔድያ",
      "የባለ",
      "ብዙ",
      "ቋንቋ",
      "የተሟላ",
      "ትክክለኛና",
      "ነጻ",
      "መዝገበ",
      "ዕውቀት",
      "ኢንሳይክሎፒዲያ",
      "ነው",
      "ማንኛውም",
    ],
  )?;

  a.close()
}

#[test]
fn test_arabic() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "الفيلم الوثائقي الأول عن ويكيبيديا يسمى \"الحقيقة بالأرقام: قصة ويكيبيديا\" (بالإنجليزية: Truth in Numbers: The Wikipedia Story)، سيتم إطلاقه في 2008.",
    &[
      "الفيلم",
      "الوثائقي",
      "الأول",
      "عن",
      "ويكيبيديا",
      "يسمى",
      "الحقيقة",
      "بالأرقام",
      "قصة",
      "ويكيبيديا",
      "بالإنجليزية",
      "Truth",
      "in",
      "Numbers",
      "The",
      "Wikipedia",
      "Story",
      "سيتم",
      "إطلاقه",
      "في",
      "2008",
    ],
  )?;

  a.close()
}

#[test]
fn test_aramaic() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "ܘܝܩܝܦܕܝܐ (ܐܢܓܠܝܐ: Wikipedia) ܗܘ ܐܝܢܣܩܠܘܦܕܝܐ ܚܐܪܬܐ ܕܐܢܛܪܢܛ ܒܠܫܢ̈ܐ ܣܓܝܐ̈ܐ܂ ܫܡܗ ܐܬܐ ܡܢ ܡ̈ܠܬܐ ܕ\"ܘܝܩܝ\" ܘ\"ܐܝܢܣܩܠܘܦܕܝܐ\"܀",
    &[
      "ܘܝܩܝܦܕܝܐ",
      "ܐܢܓܠܝܐ",
      "Wikipedia",
      "ܗܘ",
      "ܐܝܢܣܩܠܘܦܕܝܐ",
      "ܚܐܪܬܐ",
      "ܕܐܢܛܪܢܛ",
      "ܒܠܫܢ̈ܐ",
      "ܣܓܝܐ̈ܐ",
      "ܫܡܗ",
      "ܐܬܐ",
      "ܡܢ",
      "ܡ̈ܠܬܐ",
      "ܕ",
      "ܘܝܩܝ",
      "ܘ",
      "ܐܝܢܣܩܠܘܦܕܝܐ",
    ],
  )?;

  a.close()
}

#[test]
fn test_bengali() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "এই বিশ্বকোষ পরিচালনা করে উইকিমিডিয়া ফাউন্ডেশন (একটি অলাভজনক সংস্থা)। উইকিপিডিয়ার শুরু ১৫ জানুয়ারি, ২০০১ সালে। এখন পর্যন্ত ২০০টিরও বেশী ভাষায় উইকিপিডিয়া রয়েছে।",
    &[
      "এই",
      "বিশ্বকোষ",
      "পরিচালনা",
      "করে",
      "উইকিমিডিয়া",
      "ফাউন্ডেশন",
      "একটি",
      "অলাভজনক",
      "সংস্থা",
      "উইকিপিডিয়ার",
      "শুরু",
      "১৫",
      "জানুয়ারি",
      "২০০১",
      "সালে",
      "এখন",
      "পর্যন্ত",
      "২০০টিরও",
      "বেশী",
      "ভাষায়",
      "উইকিপিডিয়া",
      "রয়েছে",
    ],
  )?;

  a.close()
}

#[test]
fn test_farsi() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "ویکی پدیای انگلیسی در تاریخ ۲۵ دی ۱۳۷۹ به صورت مکملی برای دانشنامهٔ تخصصی نوپدیا نوشته شد.",
    &[
      "ویکی",
      "پدیای",
      "انگلیسی",
      "در",
      "تاریخ",
      "۲۵",
      "دی",
      "۱۳۷۹",
      "به",
      "صورت",
      "مکملی",
      "برای",
      "دانشنامهٔ",
      "تخصصی",
      "نوپدیا",
      "نوشته",
      "شد",
    ],
  )?;

  a.close()
}

#[test]
fn test_greek() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "Γράφεται σε συνεργασία από εθελοντές με το λογισμικό wiki, κάτι που σημαίνει ότι άρθρα μπορεί να προστεθούν ή να αλλάξουν από τον καθένα.",
    &[
      "Γράφεται",
      "σε",
      "συνεργασία",
      "από",
      "εθελοντές",
      "με",
      "το",
      "λογισμικό",
      "wiki",
      "κάτι",
      "που",
      "σημαίνει",
      "ότι",
      "άρθρα",
      "μπορεί",
      "να",
      "προστεθούν",
      "ή",
      "να",
      "αλλάξουν",
      "από",
      "τον",
      "καθένα",
    ],
  )?;

  a.close()
}

// The complex-context rule keeps each Thai run together. Punctuation and spaces separate the runs
// from the final number.
#[test]
fn test_thai() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "การที่ได้ต้องแสดงว่างานดี. แล้วเธอจะไปไหน? ๑๒๓๔",
    &["การที่ได้ต้องแสดงว่างานดี", "แล้วเธอจะไปไหน", "๑๒๓๔"],
  )?;

  a.close()
}

#[test]
fn test_lao() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "ສາທາລະນະລັດ ປະຊາທິປະໄຕ ປະຊາຊົນລາວ",
    &["ສາທາລະນະລັດ", "ປະຊາທິປະໄຕ", "ປະຊາຊົນລາວ"],
  )?;

  a.close()
}

#[test]
fn test_tibetan() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "སྣོན་མཛོད་དང་ལས་འདིས་བོད་ཡིག་མི་ཉམས་གོང་འཕེལ་དུ་གཏོང་བར་ཧ་ཅང་དགེ་མཚན་མཆིས་སོ། །",
    &[
      "སྣོན",
      "མཛོད",
      "དང",
      "ལས",
      "འདིས",
      "བོད",
      "ཡིག",
      "མི",
      "ཉམས",
      "གོང",
      "འཕེལ",
      "དུ",
      "གཏོང",
      "བར",
      "ཧ",
      "ཅང",
      "དགེ",
      "མཚན",
      "མཆིས",
      "སོ",
    ],
  )?;

  a.close()
}

// Emit Han ideographs individually so later filters can form bigrams. Fullwidth digits and Latin
// letters form runs.
#[test]
fn test_chinese() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "我是中国人。 １２３４ Ｔｅｓｔｓ ",
    &["我", "是", "中", "国", "人", "１２３４", "Ｔｅｓｔｓ"],
  )?;

  a.close()
}

#[test]
fn test_empty() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(&mut random(), &a, "", &[])?;
  assert_analyzes_to6(&mut random(), &a, ".", &[])?;
  assert_analyzes_to6(&mut random(), &a, " ", &[])?;

  a.close()
}

// U+0364 COMBINING LATIN SMALL LETTER E must stay attached to the preceding `o`. Dropping it used
// to split the word in two.
#[test]
fn test_lucene1545() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(&mut random(), &a, "moͤchte", &["moͤchte"])?;

  a.close()
}

// These standard analyzer examples check the same word boundaries while retaining the original
// case.
#[test]
fn test_alphanumeric_sa() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(&mut random(), &a, "B2B", &["B2B"])?;
  assert_analyzes_to6(&mut random(), &a, "2B", &["2B"])?;

  a.close()
}

// Hyphens, commas and slashes separate the words in these examples.
#[test]
fn test_delimiters_sa() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "some-dashed-phrase",
    &["some", "dashed", "phrase"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "dogs,chase,cats",
    &["dogs", "chase", "cats"],
  )?;
  assert_analyzes_to6(&mut random(), &a, "ac/dc", &["ac", "dc"])?;

  a.close()
}

// Internal apostrophes and possessive suffixes stay in the original word.
#[test]
fn test_apostrophes_sa() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(&mut random(), &a, "O'Reilly", &["O'Reilly"])?;
  assert_analyzes_to6(&mut random(), &a, "you're", &["you're"])?;
  assert_analyzes_to6(&mut random(), &a, "she's", &["she's"])?;
  assert_analyzes_to6(&mut random(), &a, "Jim's", &["Jim's"])?;
  assert_analyzes_to6(&mut random(), &a, "don't", &["don't"])?;
  assert_analyzes_to6(&mut random(), &a, "O'Reilly's", &["O'Reilly's"])?;

  a.close()
}

// Decimals, alphanumeric model numbers and dotted IP addresses remain intact.
#[test]
fn test_numeric_sa() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(&mut random(), &a, "21.35", &["21.35"])?;
  assert_analyzes_to6(&mut random(), &a, "R2D2 C3PO", &["R2D2", "C3PO"])?;
  assert_analyzes_to6(&mut random(), &a, "216.239.63.104", &["216.239.63.104"])?;

  a.close()
}

// A number between spaces forms its own token.
#[test]
fn test_text_with_numbers_sa() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "David has 5000 bones",
    &["David", "has", "5000", "bones"],
  )?;

  a.close()
}

// Quotes and punctuation fall away while differently cased words remain distinct.
#[test]
fn test_various_text_sa() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "C embedded developers wanted",
    &["C", "embedded", "developers", "wanted"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "foo bar FOO BAR",
    &["foo", "bar", "FOO", "BAR"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "foo      bar .  FOO <> BAR",
    &["foo", "bar", "FOO", "BAR"],
  )?;
  assert_analyzes_to6(&mut random(), &a, "\"QUOTED\" word", &["QUOTED", "word"])?;

  a.close()
}

// A space separates the two Hangul runs.
#[test]
fn test_korean_sa() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "안녕하세요 한글입니다",
    &["안녕하세요", "한글입니다"],
  )?;

  a.close()
}

#[test]
fn test_offsets() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to9(
    &mut random(),
    &a,
    "David has 5000 bones",
    &["David", "has", "5000", "bones"],
    Some(&[0, 6, 10, 15]),
    Some(&[5, 9, 14, 20]),
  )?;

  a.close()
}

#[test]
fn test_types() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "David has 5000 bones",
    &["David", "has", "5000", "bones"],
    Some(&["<ALPHANUM>", "<ALPHANUM>", "<NUM>", "<ALPHANUM>"]),
  )?;

  a.close()
}

// Compare just the URLs in the wiki page, in the order in which they occur.
#[test]
fn test_wiki_urls() -> Result<()> {
  let mut a = URLAnalyzer::default();
  let input = include_str!("LuceneResourcesWikiPage.html");
  let terms = include_str!("LuceneResourcesWikiPageURLs.txt")
    .lines()
    .map(str::trim)
    .filter(|line| !line.is_empty())
    .collect::<Vec<_>>();
  assert_analyzes_to6(&mut random(), &a, input, &terms)?;
  a.close()?;
  Ok(())
}

// Compare the email tokens in the random text with the reference list, preserving case.
#[test]
fn test_emails() -> Result<()> {
  let mut a = EmailAnalyzer::default();
  let input = include_str!("random.text.with.email.addresses.txt");
  let terms = include_str!("email.addresses.from.random.text.with.email.addresses.txt")
    .lines()
    .map(str::trim)
    .filter(|line| !line.is_empty())
    .collect::<Vec<_>>();
  assert_analyzes_to6(&mut random(), &a, input, &terms)?;
  a.close()?;
  Ok(())
}

// LUCENE-3880 prevents the word rule from consuming `mailto:test` as a single token.
#[test]
fn test_mailto_scheme_emails() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "mailto:test@example.org",
    &["mailto", "test@example.org"],
    Some(&["<ALPHANUM>", "<EMAIL>"]),
  )?;
  // This example records the limits of `mailto` handling. Full RFC 6068 parsing would split
  // recipients and header fields, then decode percent escapes before tokenization.
  assert_analyzes_to7(
    &mut random(),
    &a,
    "mailto:personA@example.com,personB@example.com?cc=personC@example.com&subject=Subjectivity&body=Corpusivity%20or%20something%20like%20that",
    &[
      "mailto",
      "personA@example.com",
      // The comma stays with the next recipient, and `?cc=` becomes part of the next email token.
      ",personB@example.com",
      "?cc=personC@example.com",
      "subject",
      "Subjectivity",
      "body",
      "Corpusivity",
      // Each literal `%20` leaves `20` attached to the next word.
      "20or",
      "20something",
      "20like",
      "20that",
    ],
    Some(&[
      "<ALPHANUM>",
      "<EMAIL>",
      "<EMAIL>",
      "<EMAIL>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
    ]),
  )?;

  a.close()
}

// Filter out surrounding words so the reference list needs only URLs.
#[test]
fn test_urls() -> Result<()> {
  let mut a = URLAnalyzer::default();
  let input = include_str!("random.text.with.urls.txt");
  let terms = include_str!("urls.from.random.text.with.urls.txt")
    .lines()
    .map(str::trim)
    .filter(|line| !line.is_empty())
    .collect::<Vec<_>>();
  assert_analyzes_to6(&mut random(), &a, input, &terms)?;
  a.close()?;
  Ok(())
}

#[test]
fn test_unicode_word_breaks() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  WordBreakTestUnicode_12_1_0::test(&a)?;
  a.close()
}

// The first Han character occupies two UTF-16 units and produces one ideographic token.
#[test]
fn test_supplementary() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "𩬅艱鍟䇹愯瀛",
    &["𩬅", "艱", "鍟", "䇹", "愯", "瀛"],
    Some(&[
      "<IDEOGRAPHIC>",
      "<IDEOGRAPHIC>",
      "<IDEOGRAPHIC>",
      "<IDEOGRAPHIC>",
      "<IDEOGRAPHIC>",
      "<IDEOGRAPHIC>",
    ]),
  )?;

  a.close()
}

#[test]
fn test_korean() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "훈민정음",
    &["훈민정음"],
    Some(&["<HANGUL>"]),
  )?;

  a.close()
}

// The scanner emits Han and Hiragana characters individually and groups the Katakana run.
#[test]
fn test_japanese() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "仮名遣い カタカナ",
    &["仮", "名", "遣", "い", "カタカナ"],
    Some(&[
      "<IDEOGRAPHIC>",
      "<IDEOGRAPHIC>",
      "<IDEOGRAPHIC>",
      "<HIRAGANA>",
      "<KATAKANA>",
    ]),
  )?;

  a.close()
}

// U+3099 stays attached to the preceding Hiragana, Katakana, Han or Hangul character.
#[test]
fn test_combining_marks() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  check_one_term(&mut random(), &a, "ざ", "ざ")?;
  check_one_term(&mut random(), &a, "ザ", "ザ")?;
  check_one_term(&mut random(), &a, "壹゙", "壹゙")?;
  check_one_term(&mut random(), &a, "아゙", "아゙")?;

  a.close()
}

// Consecutive mid-word punctuation marks force a break, even when a single mark would join the
// surrounding characters.
#[test]
fn test_mid() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  // A colon (MidLetter) can join two letters.
  assert_analyzes_to6(&mut random(), &a, "A:B", &["A:B"])?;
  assert_analyzes_to6(&mut random(), &a, "A::B", &["A", "B"])?;
  // A period (MidNumLet) can join two digits or two letters.
  assert_analyzes_to6(&mut random(), &a, "1.2", &["1.2"])?;
  assert_analyzes_to6(&mut random(), &a, "A.B", &["A.B"])?;
  assert_analyzes_to6(&mut random(), &a, "1..2", &["1", "2"])?;
  assert_analyzes_to6(&mut random(), &a, "A..B", &["A", "B"])?;
  // A comma (MidNum) can join two digits.
  assert_analyzes_to6(&mut random(), &a, "1,2", &["1,2"])?;
  assert_analyzes_to6(&mut random(), &a, "1,,2", &["1", "2"])?;
  // Mixing MidLetter or MidNum with MidNumLet still breaks a word or number in either order.
  assert_analyzes_to6(&mut random(), &a, "A.:B", &["A", "B"])?;
  assert_analyzes_to6(&mut random(), &a, "A:.B", &["A", "B"])?;
  assert_analyzes_to6(&mut random(), &a, "1,.2", &["1", "2"])?;
  assert_analyzes_to6(&mut random(), &a, "1.,2", &["1", "2"])?;
  // An underscore (ExtendNumLet) joins adjacent runs. The same punctuation rules still apply
  // within each run.
  assert_analyzes_to6(&mut random(), &a, "A:B_A:B", &["A:B_A:B"])?;
  assert_analyzes_to6(&mut random(), &a, "A:B_A::B", &["A:B_A", "B"])?;
  assert_analyzes_to6(&mut random(), &a, "1.2_1.2", &["1.2_1.2"])?;
  assert_analyzes_to6(&mut random(), &a, "A.B_A.B", &["A.B_A.B"])?;
  assert_analyzes_to6(&mut random(), &a, "1.2_1..2", &["1.2_1", "2"])?;
  assert_analyzes_to6(&mut random(), &a, "A.B_A..B", &["A.B_A", "B"])?;
  assert_analyzes_to6(&mut random(), &a, "1,2_1,2", &["1,2_1,2"])?;
  assert_analyzes_to6(&mut random(), &a, "1,2_1,,2", &["1,2_1", "2"])?;
  assert_analyzes_to6(&mut random(), &a, "C_A.:B", &["C_A", "B"])?;
  assert_analyzes_to6(&mut random(), &a, "C_A:.B", &["C_A", "B"])?;
  assert_analyzes_to6(&mut random(), &a, "3_1,.2", &["3_1", "2"])?;
  assert_analyzes_to6(&mut random(), &a, "3_1.,2", &["3_1", "2"])?;

  a.close()
}

// Adjacent emoji without a joiner produce separate tokens.
#[test]
fn test_emoji() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "💩 💩💩",
    &["💩", "💩", "💩"],
    Some(&["<EMOJI>", "<EMOJI>", "<EMOJI>"]),
  )?;

  a.close()
}

// Zero width joiners bind the pictographs into a single emoji sequence.
#[test]
fn test_emoji_sequence() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to7(&mut random(), &a, "👩‍❤️‍👩", &["👩‍❤️‍👩"], Some(&["<EMOJI>"]))?;

  a.close()
}

// The skin tone modifier stays with its base inside the joined sequence.
#[test]
fn test_emoji_sequence_with_modifier() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to7(&mut random(), &a, "👨🏼‍⚕️", &["👨🏼‍⚕️"], Some(&["<EMOJI>"]))?;

  a.close()
}

// Pair regional indicators from the left, producing one token per flag.
#[test]
fn test_emoji_regional_indicator() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "🇺🇸🇺🇸",
    &["🇺🇸", "🇺🇸"],
    Some(&["<EMOJI>", "<EMOJI>"]),
  )?;

  a.close()
}

#[test]
fn test_emoji_variation_sequence() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  // The emoji presentation selector U+FE0F and the combining keycap form part of each emoji.
  assert_analyzes_to7(&mut random(), &a, "#️⃣", &["#️⃣"], Some(&["<EMOJI>"]))?;
  assert_analyzes_to7(&mut random(), &a, "3️⃣", &["3️⃣"], Some(&["<EMOJI>"]))?;
  // With U+FE0E the hash sign yields no token. The digit keeps this text presentation selector
  // because the selector has the Extend word break property.
  assert_analyzes_to7(&mut random(), &a, "#︎", &[], Some(&[]))?;
  assert_analyzes_to7(&mut random(), &a, "3︎", &["3︎"], Some(&["<NUM>"]))?;
  // U+2B55 HEAVY LARGE CIRCLE is an emoji on its own. The text selector is excluded and
  // interrupts the joined sequence below.
  assert_analyzes_to7(&mut random(), &a, "⭕︎", &["⭕"], Some(&["<EMOJI>"]))?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "⭕︎‍⭕︎",
    &["⭕", "‍⭕"],
    Some(&["<EMOJI>", "<EMOJI>"]),
  )?;

  a.close()
}

// The black flag, the invisible tag letters spelling `gbeng` and the cancel tag form the England
// flag.
#[test]
fn test_emoji_tag_sequence() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  assert_analyzes_to7(&mut random(), &a, "🏴󠁧󠁢󠁥󠁮󠁧󠁿", &["🏴󠁧󠁢󠁥󠁮󠁧󠁿"], Some(&["<EMOJI>"]))?;

  a.close()
}

#[test]
fn test_emoji_tokenization() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  // The emoji breaks a run of Latin letters on both sides.
  assert_analyzes_to7(
    &mut random(),
    &a,
    "poo💩poo",
    &["poo", "💩", "poo"],
    Some(&["<ALPHANUM>", "<EMOJI>", "<ALPHANUM>"]),
  )?;
  // Each Han character and each surrounding emoji has its own token and type.
  assert_analyzes_to7(
    &mut random(),
    &a,
    "💩中國💩",
    &["💩", "中", "國", "💩"],
    Some(&["<EMOJI>", "<IDEOGRAPHIC>", "<IDEOGRAPHIC>", "<EMOJI>"]),
  )?;

  a.close()
}

#[test]
fn test_unicode_emoji_tests() -> Result<()> {
  let mut a = TokenizerAnalyzer::default();
  EmojiTokenizationTestUnicode_12_1::test(&a)?;
  a.close()
}

// Check the bare tokenizer on randomized text.
#[test]
fn test_random_strings() -> Result<()> {
  let a = Arc::new(TokenizerAnalyzer::default());
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  Ok(())
}

// Longer random inputs exercise the scanner across repeated window boundaries.
#[test]
fn test_random_huge_strings() -> Result<()> {
  let a = Arc::new(TokenizerAnalyzer::default());
  check_random_data(&mut random(), &a, 3 * random_multiplier(), 8192)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  Ok(())
}

// Check that each listed top-level domain completes a bare URL at end of input.
#[test]
fn test_example_urls() -> Result<()> {
  let analyzer = TokenizerAnalyzer::default();
  for tld in include_str!("TLDs.txt")
    .lines()
    .filter(|line| !line.trim_start().starts_with('#') && !line.trim().is_empty())
  {
    let url = format!("example.{tld}");
    assert_analyzes_to7(&mut random(), &analyzer, &url, &[&url], Some(&["<URL>"]))?;
  }
  Ok(())
}
