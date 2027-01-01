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
use crate::analysis::common::analysis_impl::email::uax29_url_email_tokenizer_factory::UAX29URLEmailTokenizerFactory;
use crate::core::analysis::{token_stream::TokenStream, tokenizer_factory::TokenizerFactory};
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::tokenizer_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, new_attribute_factory,
};
#[allow(dead_code)] // for quick search
struct TestUAX29URLEmailTokenizerFactory;

// The factory preserves the combining accent, apostrophe and original case.
#[test]
fn test_uax29_url_email_tokenizer() -> Result<()> {
  let reader = "Whát's this thing do?".into();
  let mut stream = tokenizer_factory(UAX29URLEmailTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader)?;
  assert_token_stream_contents12(&mut stream, &["Whát's", "this", "thing", "do"])?;

  Ok(())
}

#[test]
fn test_arabic() -> Result<()> {
  let reader="الفيلم الوثائقي الأول عن ويكيبيديا يسمى \"الحقيقة بالأرقام: قصة ويكيبيديا\" (بالإنجليزية: Truth in Numbers: The Wikipedia Story)، سيتم إطلاقه في 2008.".into();
  let mut stream = tokenizer_factory(UAX29URLEmailTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader)?;
  assert_token_stream_contents12(
    &mut stream,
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

  Ok(())
}

#[test]
fn test_chinese() -> Result<()> {
  let reader = "我是中国人。 １２３４ Ｔｅｓｔｓ ".into();
  let mut stream = tokenizer_factory(UAX29URLEmailTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader)?;
  assert_token_stream_contents12(
    &mut stream,
    &["我", "是", "中", "国", "人", "１２３４", "Ｔｅｓｔｓ"],
  )?;

  Ok(())
}

#[test]
fn test_korean() -> Result<()> {
  let reader = "안녕하세요 한글입니다".into();
  let mut stream = tokenizer_factory(UAX29URLEmailTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader)?;
  assert_token_stream_contents12(&mut stream, &["안녕하세요", "한글입니다"])?;

  Ok(())
}

#[test]
fn test_hyphen() -> Result<()> {
  let reader = "some-dashed-phrase".into();
  let mut stream = tokenizer_factory(UAX29URLEmailTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader)?;
  assert_token_stream_contents12(&mut stream, &["some", "dashed", "phrase"])?;

  Ok(())
}

// Mix URLs from `urls.from.random.text.with.urls.txt` with ordinary words. The tokenizer must
// emit both in their original order.
#[test]
fn test_urls() -> Result<()> {
  let reader="http://johno.jsmf.net/knowhow/ngrams/index.php?table=en-dickens-word-2gram&paragraphs=50&length=200&no-ads=on\n some extra\nWords thrown in here. http://c5-3486.bisynxu.FR/aI.YnNms/ samba Halta gamba ftp://119.220.152.185/JgJgdZ/31aW5c/viWlfQSTs5/1c8U5T/ih5rXx/YfUJ/xBW1uHrQo6.R\nM19nq.0URV4A.Me.CC/mj0kgt6hue/dRXv8YVLOw9v/CIOqb\nHttps://yu7v33rbt.vC6U3.XN--KPRW13D/y%4fMSzkGFlm/wbDF4m inter Locutio [c2d4::]/%471j5l/j3KFN%AAAn/Fip-NisKH/\nfile:///aXvSZS34is/eIgM8s~U5dU4Ifd%c7 blah Sirrah woof http://[a42:a7b6::]/qSmxSUU4z/%52qVl4\n".into();
  let mut stream = tokenizer_factory(UAX29URLEmailTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader)?;
  assert_token_stream_contents12(
    &mut stream,
    &[
      "http://johno.jsmf.net/knowhow/ngrams/index.php?table=en-dickens-word-2gram&paragraphs=50&length=200&no-ads=on",
      "some",
      "extra",
      "Words",
      "thrown",
      "in",
      "here",
      "http://c5-3486.bisynxu.FR/aI.YnNms/",
      "samba",
      "Halta",
      "gamba",
      "ftp://119.220.152.185/JgJgdZ/31aW5c/viWlfQSTs5/1c8U5T/ih5rXx/YfUJ/xBW1uHrQo6.R",
      "M19nq.0URV4A.Me.CC/mj0kgt6hue/dRXv8YVLOw9v/CIOqb",
      "Https://yu7v33rbt.vC6U3.XN--KPRW13D/y%4fMSzkGFlm/wbDF4m",
      "inter",
      "Locutio",
      "[c2d4::]/%471j5l/j3KFN%AAAn/Fip-NisKH/",
      "file:///aXvSZS34is/eIgM8s~U5dU4Ifd%c7",
      "blah",
      "Sirrah",
      "woof",
      "http://[a42:a7b6::]/qSmxSUU4z/%52qVl4",
    ],
  )?;

  Ok(())
}

// Use addresses from `email.addresses.from.random.text.with.email.addresses.txt` to cover quoted
// local parts and address literals alongside ordinary words.
#[test]
fn test_emails() -> Result<()> {
  let reader=" some extra\nWords thrown in here. dJ8ngFi@avz13m.CC\nkU-l6DS@[082.015.228.189]\n\"%U\u{0012}@?\\B\"@Fl2d.md samba Halta gamba Bvd#@tupjv.sn\nSBMm0Nm.oyk70.rMNdd8k.#ru3LI.gMMLBI.0dZRD4d.RVK2nY@au58t.B13albgy4u.mt\n~+Kdz@3mousnl.SE\n inter Locutio C'ts`@Vh4zk.uoafcft-dr753x4odt04q.UY\n}0tzWYDBuy@cSRQAABB9B.7c8xawf75-cyo.PM blah Sirrah woof lMahAA.j/5.RqUjS745.DtkcYdi@d2-4gb-l6.ae\nlv'p@tqk.vj5s0tgl.0dlu7su3iyiaz.dqso.494.3hb76.XN--MGBAAM7A8H\n".into();
  let mut stream = tokenizer_factory(UAX29URLEmailTokenizerFactory::new, &[])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader)?;
  assert_token_stream_contents12(
    &mut stream,
    &[
      "some",
      "extra",
      "Words",
      "thrown",
      "in",
      "here",
      "dJ8ngFi@avz13m.CC",
      "kU-l6DS@[082.015.228.189]",
      "\"%U\u{0012}@?\\B\"@Fl2d.md",
      "samba",
      "Halta",
      "gamba",
      "Bvd#@tupjv.sn",
      "SBMm0Nm.oyk70.rMNdd8k.#ru3LI.gMMLBI.0dZRD4d.RVK2nY@au58t.B13albgy4u.mt",
      "~+Kdz@3mousnl.SE",
      "inter",
      "Locutio",
      "C'ts`@Vh4zk.uoafcft-dr753x4odt04q.UY",
      "}0tzWYDBuy@cSRQAABB9B.7c8xawf75-cyo.PM",
      "blah",
      "Sirrah",
      "woof",
      "lMahAA.j/5.RqUjS745.DtkcYdi@d2-4gb-l6.ae",
      "lv'p@tqk.vj5s0tgl.0dlu7su3iyiaz.dqso.494.3hb76.XN--MGBAAM7A8H",
    ],
  )?;

  Ok(())
}

#[test]
fn test_max_token_length() -> Result<()> {
  // The 700-character word fits in the configured 1,000-unit window as one token.
  let long_word = "abcdefg".repeat(100);
  let content = format!("one two three {long_word} four five six");
  let reader = content.into();
  let mut stream = tokenizer_factory(
    UAX29URLEmailTokenizerFactory::new,
    &["maxTokenLength", "1000"],
  )?
  .create_with_att(new_attribute_factory()?)?;
  stream.set_reader(reader)?;
  assert_token_stream_contents12(
    &mut stream,
    &["one", "two", "three", &long_word, "four", "five", "six"],
  )?;

  Ok(())
}

// Unknown parameters fail when the factory parses the map.
#[test]
fn test_bogus_arguments() -> Result<()> {
  let err = tokenizer_factory(
    UAX29URLEmailTokenizerFactory::new,
    &["bogusArg", "bogusValue"],
  )
  .expect_err("bogus argument");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(err.to_string().contains("Unknown parameters"));

  Ok(())
}

// The factory parses the signed integer. Creating the tokenizer rejects the negative limit.
#[test]
fn test_illegal_arguments() -> Result<()> {
  let err = tokenizer_factory(
    UAX29URLEmailTokenizerFactory::new,
    &["maxTokenLength", "-1"],
  )?
  .create()
  .err()
  .expect("invalid token length");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(
    err
      .to_string()
      .contains("maxTokenLength must be greater than zero")
  );

  Ok(())
}
