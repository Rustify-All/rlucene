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
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::analysis::common::analysis_impl::miscellaneous::ascii_folding_filter::ASCIIFoldingFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use rand::RngExt;
use rand::rngs::StdRng;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestASCIIFoldingFilter;

fn whitespace_mock_tokenizer(text: &str) -> Result<MockTokenizer<StdRng>> {
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(text.into())?;
  Ok(stream)
}

fn assert_next_terms(
  expected_unfolded: &str,
  expected_folded: &str,
  filter: &mut ASCIIFoldingFilter<MockTokenizer<StdRng>>,
) -> Result<()> {
  assert!(filter.increment_token()?);
  assert_eq!(expected_folded, filter.get_attribute_source().to_string());
  if filter.is_preserve_original() && expected_unfolded != expected_folded {
    assert!(filter.increment_token()?);
    assert_eq!(expected_unfolded, filter.get_attribute_source().to_string());
  }
  Ok(())
}

#[test]
fn test_latin1_accents() -> Result<()> {
  let stream = whitespace_mock_tokenizer(
    "Des mot clés À LA CHAÎNE À Á Â Ã Ä Å Æ Ç È É Ê Ë Ì Í Î Ï Ĳ Ð Ñ Ò Ó Ô Õ Ö Ø Œ Þ Ù Ú Û Ü Ý Ÿ à á â ã ä å æ ç è é ê ë ì í î ï ĳ ð ñ ò ó ô õ ö ø œ ß þ ù ú û ü ý ÿ ﬁ ﬂ",
  )?;
  let mut filter = ASCIIFoldingFilter::with_preserve_original(stream, random().random());
  filter.reset()?;
  for (unfolded, folded) in [
    ("Des", "Des"),
    ("mot", "mot"),
    ("clés", "cles"),
    ("À", "A"),
    ("LA", "LA"),
    ("CHAÎNE", "CHAINE"),
    ("À", "A"),
    ("Á", "A"),
    ("Â", "A"),
    ("Ã", "A"),
    ("Ä", "A"),
    ("Å", "A"),
    ("Æ", "AE"),
    ("Ç", "C"),
    ("È", "E"),
    ("É", "E"),
    ("Ê", "E"),
    ("Ë", "E"),
    ("Ì", "I"),
    ("Í", "I"),
    ("Î", "I"),
    ("Ï", "I"),
    ("Ĳ", "IJ"),
    ("Ð", "D"),
    ("Ñ", "N"),
    ("Ò", "O"),
    ("Ó", "O"),
    ("Ô", "O"),
    ("Õ", "O"),
    ("Ö", "O"),
    ("Ø", "O"),
    ("Œ", "OE"),
    ("Þ", "TH"),
    ("Ù", "U"),
    ("Ú", "U"),
    ("Û", "U"),
    ("Ü", "U"),
    ("Ý", "Y"),
    ("Ÿ", "Y"),
    ("à", "a"),
    ("á", "a"),
    ("â", "a"),
    ("ã", "a"),
    ("ä", "a"),
    ("å", "a"),
    ("æ", "ae"),
    ("ç", "c"),
    ("è", "e"),
    ("é", "e"),
    ("ê", "e"),
    ("ë", "e"),
    ("ì", "i"),
    ("í", "i"),
    ("î", "i"),
    ("ï", "i"),
    ("ĳ", "ij"),
    ("ð", "d"),
    ("ñ", "n"),
    ("ò", "o"),
    ("ó", "o"),
    ("ô", "o"),
    ("õ", "o"),
    ("ö", "o"),
    ("ø", "o"),
    ("œ", "oe"),
    ("ß", "ss"),
    ("þ", "th"),
    ("ù", "u"),
    ("ú", "u"),
    ("û", "u"),
    ("ü", "u"),
    ("ý", "y"),
    ("ÿ", "y"),
    ("ﬁ", "fi"),
    ("ﬂ", "fl"),
  ] {
    assert_next_terms(unfolded, folded, &mut filter)?;
  }
  assert!(!filter.increment_token()?);
  Ok(())
}

// Unmodified tokens must not be duplicated when the original is preserved.
#[test]
fn test_unmodified_letters() -> Result<()> {
  let stream = whitespace_mock_tokenizer("§ ¦ ¤ END")?;
  let mut filter = ASCIIFoldingFilter::with_preserve_original(stream, true);
  filter.reset()?;
  for term in ["§", "¦", "¤", "END"] {
    assert_next_terms(term, term, &mut filter)?;
  }
  assert!(!filter.increment_token()?);
  Ok(())
}

#[test]
fn test_all_foldings() -> Result<()> {
  // Each character in the first string folds to the second string.
  let foldings = [
    ("ÀÁÂÃÄÅĀĂĄƏǍǞǠǺȀȂȦȺᴀḀẠẢẤẦẨẪẬẮẰẲẴẶⒶＡ", "A"),
    ("àáâãäåāăąǎǟǡǻȁȃȧɐəɚᶏḁᶕẚạảấầẩẫậắằẳẵặₐₔⓐⱥⱯａ", "a"),
    ("Ꜳ", "AA"),
    ("ÆǢǼᴁ", "AE"),
    ("Ꜵ", "AO"),
    ("Ꜷ", "AU"),
    ("ꜸꜺ", "AV"),
    ("Ꜽ", "AY"),
    ("⒜", "(a)"),
    ("ꜳ", "aa"),
    ("æǣǽᴂ", "ae"),
    ("ꜵ", "ao"),
    ("ꜷ", "au"),
    ("ꜹꜻ", "av"),
    ("ꜽ", "ay"),
    ("ƁƂɃʙᴃḂḄḆⒷＢ", "B"),
    ("ƀƃɓᵬᶀḃḅḇⓑｂ", "b"),
    ("⒝", "(b)"),
    ("ÇĆĈĊČƇȻʗᴄḈⒸＣ", "C"),
    ("çćĉċčƈȼɕḉↄⓒꜾꜿｃ", "c"),
    ("⒞", "(c)"),
    ("ÐĎĐƉƊƋᴅᴆḊḌḎḐḒⒹꝹＤ", "D"),
    ("ðďđƌȡɖɗᵭᶁᶑḋḍḏḑḓⓓꝺｄ", "d"),
    ("ǄǱ", "DZ"),
    ("ǅǲ", "Dz"),
    ("⒟", "(d)"),
    ("ȸ", "db"),
    ("ǆǳʣʥ", "dz"),
    ("ÈÉÊËĒĔĖĘĚƎƐȄȆȨɆᴇḔḖḘḚḜẸẺẼẾỀỂỄỆⒺⱻＥ", "E"),
    ("èéêëēĕėęěǝȅȇȩɇɘɛɜɝɞʚᴈᶒᶓᶔḕḗḙḛḝẹẻẽếềểễệₑⓔⱸｅ", "e"),
    ("⒠", "(e)"),
    ("ƑḞⒻꜰꝻꟻＦ", "F"),
    ("ƒᵮᶂḟẛⓕꝼｆ", "f"),
    ("⒡", "(f)"),
    ("ﬀ", "ff"),
    ("ﬃ", "ffi"),
    ("ﬄ", "ffl"),
    ("ﬁ", "fi"),
    ("ﬂ", "fl"),
    ("ĜĞĠĢƓǤǥǦǧǴɢʛḠⒼꝽꝾＧ", "G"),
    ("ĝğġģǵɠɡᵷᵹᶃḡⓖꝿｇ", "g"),
    ("⒢", "(g)"),
    ("ĤĦȞʜḢḤḦḨḪⒽⱧⱵＨ", "H"),
    ("ĥħȟɥɦʮʯḣḥḧḩḫẖⓗⱨⱶｈ", "h"),
    ("Ƕ", "HV"),
    ("⒣", "(h)"),
    ("ƕ", "hv"),
    ("ÌÍÎÏĨĪĬĮİƖƗǏȈȊɪᵻḬḮỈỊⒾꟾＩ", "I"),
    ("ìíîïĩīĭįıǐȉȋɨᴉᵢᵼᶖḭḯỉịⁱⓘｉ", "i"),
    ("Ĳ", "IJ"),
    ("⒤", "(i)"),
    ("ĳ", "ij"),
    ("ĴɈᴊⒿＪ", "J"),
    ("ĵǰȷɉɟʄʝⓙⱼｊ", "j"),
    ("⒥", "(j)"),
    ("ĶƘǨᴋḰḲḴⓀⱩꝀꝂꝄＫ", "K"),
    ("ķƙǩʞᶄḱḳḵⓚⱪꝁꝃꝅｋ", "k"),
    ("⒦", "(k)"),
    ("ĹĻĽĿŁȽʟᴌḶḸḺḼⓁⱠⱢꝆꝈꞀＬ", "L"),
    ("ĺļľŀłƚȴɫɬɭᶅḷḹḻḽⓛⱡꝇꝉꞁｌ", "l"),
    ("Ǉ", "LJ"),
    ("Ỻ", "LL"),
    ("ǈ", "Lj"),
    ("⒧", "(l)"),
    ("ǉ", "lj"),
    ("ỻ", "ll"),
    ("ʪ", "ls"),
    ("ʫ", "lz"),
    ("ƜᴍḾṀṂⓂⱮꟽꟿＭ", "M"),
    ("ɯɰɱᵯᶆḿṁṃⓜｍ", "m"),
    ("⒨", "(m)"),
    ("ÑŃŅŇŊƝǸȠɴᴎṄṆṈṊⓃＮ", "N"),
    ("ñńņňŉŋƞǹȵɲɳᵰᶇṅṇṉṋⁿⓝｎ", "n"),
    ("Ǌ", "NJ"),
    ("ǋ", "Nj"),
    ("⒩", "(n)"),
    ("ǌ", "nj"),
    ("ÒÓÔÕÖØŌŎŐƆƟƠǑǪǬǾȌȎȪȬȮȰᴏᴐṌṎṐṒỌỎỐỒỔỖỘỚỜỞỠỢⓄꝊꝌＯ", "O"),
    ("òóôõöøōŏőơǒǫǭǿȍȏȫȭȯȱɔɵᴖᴗᶗṍṏṑṓọỏốồổỗộớờởỡợₒⓞⱺꝋꝍｏ", "o"),
    ("Œɶ", "OE"),
    ("Ꝏ", "OO"),
    ("Ȣᴕ", "OU"),
    ("⒪", "(o)"),
    ("œᴔ", "oe"),
    ("ꝏ", "oo"),
    ("ȣ", "ou"),
    ("ƤᴘṔṖⓅⱣꝐꝒꝔＰ", "P"),
    ("ƥᵱᵽᶈṕṗⓟꝑꝓꝕꟼｐ", "p"),
    ("⒫", "(p)"),
    ("ɊⓆꝖꝘＱ", "Q"),
    ("ĸɋʠⓠꝗꝙｑ", "q"),
    ("⒬", "(q)"),
    ("ȹ", "qp"),
    ("ŔŖŘȐȒɌʀʁᴙᴚṘṚṜṞⓇⱤꝚꞂＲ", "R"),
    ("ŕŗřȑȓɍɼɽɾɿᵣᵲᵳᶉṙṛṝṟⓡꝛꞃｒ", "r"),
    ("⒭", "(r)"),
    ("ŚŜŞŠȘṠṢṤṦṨⓈꜱꞅＳ", "S"),
    ("śŝşšſșȿʂᵴᶊṡṣṥṧṩẜẝⓢꞄｓ", "s"),
    ("ẞ", "SS"),
    ("⒮", "(s)"),
    ("ß", "ss"),
    ("ﬆ", "st"),
    ("ŢŤŦƬƮȚȾᴛṪṬṮṰⓉꞆＴ", "T"),
    ("ţťŧƫƭțȶʇʈᵵṫṭṯṱẗⓣⱦｔ", "t"),
    ("ÞꝦ", "TH"),
    ("Ꜩ", "TZ"),
    ("⒯", "(t)"),
    ("ʨ", "tc"),
    ("þᵺꝧ", "th"),
    ("ʦ", "ts"),
    ("ꜩ", "tz"),
    ("ÙÚÛÜŨŪŬŮŰŲƯǓǕǗǙǛȔȖɄᴜᵾṲṴṶṸṺỤỦỨỪỬỮỰⓊＵ", "U"),
    ("ùúûüũūŭůűųưǔǖǘǚǜȕȗʉᵤᶙṳṵṷṹṻụủứừửữựⓤｕ", "u"),
    ("⒰", "(u)"),
    ("ᵫ", "ue"),
    ("ƲɅᴠṼṾỼⓋꝞꝨＶ", "V"),
    ("ʋʌᵥᶌṽṿⓥⱱⱴꝟｖ", "v"),
    ("Ꝡ", "VY"),
    ("⒱", "(v)"),
    ("ꝡ", "vy"),
    ("ŴǷᴡẀẂẄẆẈⓌⱲＷ", "W"),
    ("ŵƿʍẁẃẅẇẉẘⓦⱳｗ", "w"),
    ("⒲", "(w)"),
    ("ẊẌⓍＸ", "X"),
    ("ᶍẋẍₓⓧｘ", "x"),
    ("⒳", "(x)"),
    ("ÝŶŸƳȲɎʏẎỲỴỶỸỾⓎＹ", "Y"),
    ("ýÿŷƴȳɏʎẏẙỳỵỷỹỿⓨｙ", "y"),
    ("⒴", "(y)"),
    ("ŹŻŽƵȜȤᴢẐẒẔⓏⱫꝢＺ", "Z"),
    ("źżžƶȝȥɀʐʑᵶᶎẑẓẕⓩⱬꝣｚ", "z"),
    ("⒵", "(z)"),
    ("⁰₀⓪⓿０", "0"),
    ("¹₁①⓵❶➀➊１", "1"),
    ("⒈", "1."),
    ("⑴", "(1)"),
    ("²₂②⓶❷➁➋２", "2"),
    ("⒉", "2."),
    ("⑵", "(2)"),
    ("³₃③⓷❸➂➌３", "3"),
    ("⒊", "3."),
    ("⑶", "(3)"),
    ("⁴₄④⓸❹➃➍４", "4"),
    ("⒋", "4."),
    ("⑷", "(4)"),
    ("⁵₅⑤⓹❺➄➎５", "5"),
    ("⒌", "5."),
    ("⑸", "(5)"),
    ("⁶₆⑥⓺❻➅➏６", "6"),
    ("⒍", "6."),
    ("⑹", "(6)"),
    ("⁷₇⑦⓻❼➆➐７", "7"),
    ("⒎", "7."),
    ("⑺", "(7)"),
    ("⁸₈⑧⓼❽➇➑８", "8"),
    ("⒏", "8."),
    ("⑻", "(8)"),
    ("⁹₉⑨⓽❾➈➒９", "9"),
    ("⒐", "9."),
    ("⑼", "(9)"),
    ("⑩⓾❿➉➓", "10"),
    ("⒑", "10."),
    ("⑽", "(10)"),
    ("⑪⓫", "11"),
    ("⒒", "11."),
    ("⑾", "(11)"),
    ("⑫⓬", "12"),
    ("⒓", "12."),
    ("⑿", "(12)"),
    ("⑬⓭", "13"),
    ("⒔", "13."),
    ("⒀", "(13)"),
    ("⑭⓮", "14"),
    ("⒕", "14."),
    ("⒁", "(14)"),
    ("⑮⓯", "15"),
    ("⒖", "15."),
    ("⒂", "(15)"),
    ("⑯⓰", "16"),
    ("⒗", "16."),
    ("⒃", "(16)"),
    ("⑰⓱", "17"),
    ("⒘", "17."),
    ("⒄", "(17)"),
    ("⑱⓲", "18"),
    ("⒙", "18."),
    ("⒅", "(18)"),
    ("⑲⓳", "19"),
    ("⒚", "19."),
    ("⒆", "(19)"),
    ("⑳⓴", "20"),
    ("⒛", "20."),
    ("⒇", "(20)"),
    ("«»“”„″‶❝❞❮❯＂", "\""),
    ("‘’‚‛′‵‹›❛❜＇", "'"),
    ("‐‑‒–—⁻₋－", "-"),
    ("⁅❲［", "["),
    ("⁆❳］", "]"),
    ("⁽₍❨❪（", "("),
    ("⸨", "(("),
    ("⁾₎❩❫）", ")"),
    ("⸩", "))"),
    ("❬❰＜", "<"),
    ("❭❱＞", ">"),
    ("❴｛", "{"),
    ("❵｝", "}"),
    ("⁺₊＋", "+"),
    ("⁼₌＝", "="),
    ("！", "!"),
    ("‼", "!!"),
    ("⁉", "!?"),
    ("＃", "#"),
    ("＄", "$"),
    ("⁒％", "%"),
    ("＆", "&"),
    ("⁎＊", "*"),
    ("，", ","),
    ("．", "."),
    ("⁄／", "/"),
    ("：", ":"),
    ("⁏；", ";"),
    ("？", "?"),
    ("⁇", "??"),
    ("⁈", "?!"),
    ("＠", "@"),
    ("＼", "\\"),
    ("‸＾", "^"),
    ("＿", "_"),
    ("⁓～", "~"),
  ];
  let mut expected_unfolded_tokens = Vec::new();
  let mut expected_folded_tokens = Vec::new();
  let mut input_text = String::new();
  for (unfolded, folded) in foldings {
    if !input_text.is_empty() {
      input_text.push(' ');
    }
    input_text.push_str(unfolded);
    expected_unfolded_tokens.push(unfolded);
    expected_folded_tokens.push(folded.repeat(unfolded.chars().count()));
  }
  let stream = whitespace_mock_tokenizer(&input_text)?;
  let mut filter = ASCIIFoldingFilter::with_preserve_original(stream, random().random());
  filter.reset()?;
  for (unfolded, folded) in expected_unfolded_tokens
    .into_iter()
    .zip(expected_folded_tokens)
  {
    assert_next_terms(unfolded, &folded, &mut filter)?;
  }
  assert!(!filter.increment_token()?);
  Ok(())
}

#[test]
fn test_random_strings() -> Result<()> {
  let a = Arc::new(FoldingAnalyzer::<false> {
    stored_value: AnalyzerStoredValue::new(),
  });
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()
}

#[test]
fn test_empty_term() -> Result<()> {
  let mut a = FoldingAnalyzer::<true> {
    stored_value: AnalyzerStoredValue::new(),
  };
  check_one_term(&mut random(), &a, "", "")?;
  a.close()
}

struct FoldingAnalyzer<const KEYWORD: bool> {
  stored_value: AnalyzerStoredValue,
}

impl<const KEYWORD: bool> Analyzer for FoldingAnalyzer<KEYWORD> {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let filter: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = if KEYWORD {
      let tokenizer = KeywordTokenizer::new()?;
      Box::new(ASCIIFoldingFilter::with_preserve_original(
        tokenizer,
        random().random(),
      ))
    } else {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      Box::new(ASCIIFoldingFilter::with_preserve_original(
        tokenizer,
        random().random(),
      ))
    };
    Ok(TokenStreamComponents::new(filter, None))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
impl<const KEYWORD: bool> Closeable for FoldingAnalyzer<KEYWORD> {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}
