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
use crate::analysis::common::analysis_impl::email::uax29_url_email_analyzer::UAX29URLEmailAnalyzer;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to6, assert_analyzes_to7, assert_analyzes_to9, check_one_term, check_random_data,
};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct TestUAX29URLEmailAnalyzer;

// The first word follows enough whitespace to force several refills.
#[test]
fn test_huge_doc() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  let input = format!("{}testing 1234", " ".repeat(4094));
  assert_analyzes_to6(&mut random(), &a, &input, &["testing", "1234"])?;

  a.close()
}

#[test]
fn test_armenian() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "Վիքիպեդիայի 13 միլիոն հոդվածները (4,600` հայերեն վիքիպեդիայում) գրվել են կամավորների կողմից ու համարյա բոլոր հոդվածները կարող է խմբագրել ցանկաց մարդ ով կարող է բացել Վիքիպեդիայի կայքը։",
    &[
      "վիքիպեդիայի",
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
      "վիքիպեդիայի",
      "կայքը",
    ],
  )?;

  a.close()
}

#[test]
fn test_amharic() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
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
  let mut a = UAX29URLEmailAnalyzer::new();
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
      "truth",
      "numbers",
      "wikipedia",
      "story",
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
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "ܘܝܩܝܦܕܝܐ (ܐܢܓܠܝܐ: Wikipedia) ܗܘ ܐܝܢܣܩܠܘܦܕܝܐ ܚܐܪܬܐ ܕܐܢܛܪܢܛ ܒܠܫܢ̈ܐ ܣܓܝܐ̈ܐ܂ ܫܡܗ ܐܬܐ ܡܢ ܡ̈ܠܬܐ ܕ\"ܘܝܩܝ\" ܘ\"ܐܝܢܣܩܠܘܦܕܝܐ\"܀",
    &[
      "ܘܝܩܝܦܕܝܐ",
      "ܐܢܓܠܝܐ",
      "wikipedia",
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
  let mut a = UAX29URLEmailAnalyzer::new();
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
  let mut a = UAX29URLEmailAnalyzer::new();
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
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "Γράφεται σε συνεργασία από εθελοντές με το λογισμικό wiki, κάτι που σημαίνει ότι άρθρα μπορεί να προστεθούν ή να αλλάξουν από τον καθένα.",
    &[
      "γράφεται",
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
  let mut a = UAX29URLEmailAnalyzer::new();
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
  let mut a = UAX29URLEmailAnalyzer::new();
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
  let mut a = UAX29URLEmailAnalyzer::new();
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
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "我是中国人。 １２３４ Ｔｅｓｔｓ ",
    &["我", "是", "中", "国", "人", "１２３４", "ｔｅｓｔｓ"],
  )?;

  a.close()
}

#[test]
fn test_empty() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "", &[])?;
  assert_analyzes_to6(&mut random(), &a, ".", &[])?;
  assert_analyzes_to6(&mut random(), &a, " ", &[])?;

  a.close()
}

// U+0364 COMBINING LATIN SMALL LETTER E must stay attached to the preceding `o`. Dropping it used
// to split the word in two.
#[test]
fn test_lucene1545() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "moͤchte", &["moͤchte"])?;

  a.close()
}

// These examples from the standard analyzer check that letters and digits stay together.
#[test]
fn test_alphanumeric_sa() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "B2B", &["b2b"])?;
  assert_analyzes_to6(&mut random(), &a, "2B", &["2b"])?;

  a.close()
}

// Hyphens, commas and slashes separate the words in these examples.
#[test]
fn test_delimiters_sa() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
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

// Internal apostrophes and final possessive suffixes survive lowercasing.
#[test]
fn test_apostrophes_sa() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "O'Reilly", &["o'reilly"])?;
  assert_analyzes_to6(&mut random(), &a, "you're", &["you're"])?;
  assert_analyzes_to6(&mut random(), &a, "she's", &["she's"])?;
  assert_analyzes_to6(&mut random(), &a, "Jim's", &["jim's"])?;
  assert_analyzes_to6(&mut random(), &a, "don't", &["don't"])?;
  assert_analyzes_to6(&mut random(), &a, "O'Reilly's", &["o'reilly's"])?;

  a.close()
}

// Decimals, alphanumeric model numbers and dotted IP addresses remain intact.
#[test]
fn test_numeric_sa() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "21.35", &["21.35"])?;
  assert_analyzes_to6(&mut random(), &a, "R2D2 C3PO", &["r2d2", "c3po"])?;
  assert_analyzes_to6(&mut random(), &a, "216.239.63.104", &["216.239.63.104"])?;
  assert_analyzes_to6(&mut random(), &a, "216.239.63.104", &["216.239.63.104"])?;

  a.close()
}

// A number between spaces forms its own token.
#[test]
fn test_text_with_numbers_sa() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "David has 5000 bones",
    &["david", "has", "5000", "bones"],
  )?;

  a.close()
}

// Quotes and punctuation fall away before the analyzer lowercases the words.
#[test]
fn test_various_text_sa() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "C embedded developers wanted",
    &["c", "embedded", "developers", "wanted"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "foo bar FOO BAR",
    &["foo", "bar", "foo", "bar"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "foo      bar .  FOO <> BAR",
    &["foo", "bar", "foo", "bar"],
  )?;
  assert_analyzes_to6(&mut random(), &a, "\"QUOTED\" word", &["quoted", "word"])?;

  a.close()
}

// A space separates the two Hangul runs.
#[test]
fn test_korean_sa() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "안녕하세요 한글입니다",
    &["안녕하세요", "한글입니다"],
  )?;

  a.close()
}

// Lowercasing changes `David` but preserves the offsets into the original input.
#[test]
fn test_offsets() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to9(
    &mut random(),
    &a,
    "David has 5000 bones",
    &["david", "has", "5000", "bones"],
    Some(&[0, 6, 10, 15]),
    Some(&[5, 9, 14, 20]),
  )?;

  a.close()
}

#[test]
fn test_types() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "david has 5000 bones",
    &["david", "has", "5000", "bones"],
    Some(&["<ALPHANUM>", "<ALPHANUM>", "<NUM>", "<ALPHANUM>"]),
  )?;

  a.close()
}

// The first Han character occupies two UTF-16 units and produces one ideographic token.
#[test]
fn test_supplementary() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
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
  let mut a = UAX29URLEmailAnalyzer::new();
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
  let mut a = UAX29URLEmailAnalyzer::new();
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
  let mut a = UAX29URLEmailAnalyzer::new();
  check_one_term(&mut random(), &a, "ざ", "ざ")?;
  check_one_term(&mut random(), &a, "ザ", "ザ")?;
  check_one_term(&mut random(), &a, "壹゙", "壹゙")?;
  check_one_term(&mut random(), &a, "아゙", "아゙")?;

  a.close()
}

// The entire address is lowercased, including the local part, while its type remains EMAIL.
#[test]
fn test_basic_emails() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "one test@example.com two three [A@example.CO.UK] \"ArakaBanassaMassanaBakarA\" <info@Info.info>",
    &[
      "one",
      "test@example.com",
      "two",
      "three",
      "a@example.co.uk",
      "arakabanassamassanabakara",
      "info@info.info",
    ],
    Some(&[
      "<ALPHANUM>",
      "<EMAIL>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<EMAIL>",
      "<ALPHANUM>",
      "<EMAIL>",
    ]),
  )?;

  a.close()
}

// LUCENE-3880 keeps the scheme separate from the address. The analyzer lowercases both tokens.
#[test]
fn test_mailto_scheme_emails() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "MAILTO:Test@Example.ORG",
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
      "persona@example.com",
      // The comma stays with the next recipient, and `?cc=` becomes part of the next email token.
      ",personb@example.com",
      "?cc=personc@example.com",
      "subject",
      "subjectivity",
      "body",
      "corpusivity",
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

// Case folding applies to the path, query and fragment as well as the scheme and host.
#[test]
fn test_basic_urls() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "a <HTTPs://example.net/omg/isnt/that/NICE?no=its&n%30t#mntl-E>b-D ftp://www.example.com/ABC.txt file:///C:/path/to/a/FILE.txt C",
    &[
      "https://example.net/omg/isnt/that/nice?no=its&n%30t#mntl-e",
      "b",
      "d",
      "ftp://www.example.com/abc.txt",
      "file:///c:/path/to/a/file.txt",
      "c",
    ],
    Some(&[
      "<URL>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<URL>",
      "<URL>",
      "<ALPHANUM>",
    ]),
  )?;

  a.close()
}

#[test]
fn test_no_scheme_urls() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  // The top-level domain `.ph` makes `index.ph` a URL without a scheme.
  assert_analyzes_to7(
    &mut random(),
    &a,
    "<index.ph>",
    &["index.ph"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "index.ph",
    &["index.ph"],
    Some(&["<URL>"]),
  )?;
  // A letter or digit immediately following `.ph` rules out a bare host. Retry from the same
  // position using the ordinary word rules (LUCENE-5391).
  assert_analyzes_to7(
    &mut random(),
    &a,
    "index.php",
    &["index.php"],
    Some(&["<ALPHANUM>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "index.phα",
    &["index.phα"],
    Some(&["<ALPHANUM>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "index-h.php",
    &["index", "h.php"],
    Some(&["<ALPHANUM>", "<ALPHANUM>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "index2.php",
    &["index2", "php"],
    Some(&["<ALPHANUM>", "<ALPHANUM>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "index2.ph９,",
    &["index2", "ph９"],
    Some(&["<ALPHANUM>", "<ALPHANUM>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com,example.ph,index.php,index2.php,example2.ph",
    &[
      "example.com",
      "example.ph",
      "index.php",
      "index2",
      "php",
      "example2.ph",
    ],
    Some(&[
      "<URL>",
      "<URL>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<URL>",
    ]),
  )?;
  // A port, path, query or fragment can extend a host without an explicit scheme.
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com:8080 example.com/path/here example.com?query=something example.com#fragment",
    &[
      "example.com:8080",
      "example.com/path/here",
      "example.com?query=something",
      "example.com#fragment",
    ],
    Some(&["<URL>", "<URL>", "<URL>", "<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com:8080/path/here?query=something#fragment",
    &["example.com:8080/path/here?query=something#fragment"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com:8080/path/here?query=something",
    &["example.com:8080/path/here?query=something"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com:8080/path/here#fragment",
    &["example.com:8080/path/here#fragment"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com:8080/path/here",
    &["example.com:8080/path/here"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com:8080?query=something#fragment",
    &["example.com:8080?query=something#fragment"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com:8080?query=something",
    &["example.com:8080?query=something"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com:8080#fragment",
    &["example.com:8080#fragment"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com/path/here?query=something#fragment",
    &["example.com/path/here?query=something#fragment"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com/path/here?query=something",
    &["example.com/path/here?query=something"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com/path/here#fragment",
    &["example.com/path/here#fragment"],
    Some(&["<URL>"]),
  )?;
  assert_analyzes_to7(
    &mut random(),
    &a,
    "example.com?query=something#fragment",
    &["example.com?query=something#fragment"],
    Some(&["<URL>"]),
  )?;

  a.close()
}

// Exercise the full filter chain on randomized text.
#[test]
fn test_random_strings() -> Result<()> {
  let a = Arc::new(UAX29URLEmailAnalyzer::new());
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  Ok(())
}

#[test]
fn test_max_token_length_default() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  // The first word of repeated letters exactly fills the default window. The extra letter in the
  // second word starts another token.
  let b_string = "b".repeat(UAX29URLEmailAnalyzer::DEFAULT_MAX_TOKEN_LENGTH);
  let input = format!("x {b_string} {b_string}b");
  assert_analyzes_to6(&mut random(), &a, &input, &["x", &b_string, &b_string, "b"])?;

  a.close()
}

// A five-unit window splits `toolong` into two tokens without losing the suffix.
#[test]
fn test_max_token_length_non_default() -> Result<()> {
  let mut a = UAX29URLEmailAnalyzer::new();
  a.set_max_token_length(5);
  assert_analyzes_to6(
    &mut random(),
    &a,
    "ab cd toolong xy z",
    &["ab", "cd", "toolo", "ng", "xy", "z"],
  )?;

  a.close()
}
