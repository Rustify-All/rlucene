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
use crate::analysis::common::analysis_impl::charfilter::html_strip_char_filter::{
  HTMLStripCharFilter, get_initial_buffer_size,
};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_filter::CharFilter;
use crate::core::analysis::reader::{Reader, ReaderEnum, StringReader};
use crate::core::index::index_writer::MAX_TERM_LENGTH;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to6, check_analysis_consistency1, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::collections::HashSet;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestHTMLStripCharFilter;

struct TestAnalyzer {
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for TestAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let ts =
      MockTokenizer::with_automaton(random(), WHITESPACE.clone(), false, MAX_TERM_LENGTH / 2);
    Ok(TokenStreamComponents::new(ts, None))
  }
  fn init_reader(&self, _field_name: &str, reader: ReaderEnum) -> ReaderEnum {
    HTMLStripCharFilter::new(reader).into()
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(TestAnalyzer);

fn new_test_analyzer() -> TestAnalyzer {
  TestAnalyzer {
    stored_value: AnalyzerStoredValue::global(),
  }
}

#[test]
fn test() -> Result<()> {
  let test = "<div class=\"foo\">this is some text</div> here is a <a href=\"#bar\">link</a> and another <a href=\"http://lucene.apache.org/\">link</a>. This is an entity: &amp; plus a &lt;.  Here is an &. <!-- is a comment -->";
  // Block tags introduce line breaks, inline links retain their text and entities decode once.
  let gold = "\nthis is some text\n here is a link and another link. This is an entity: & plus a <.  Here is an &. ";
  assert_html_strips_to(test, gold, &[])?;
  Ok(())
}

#[test]
fn test_html() -> Result<()> {
  let input = include_str!("htmlStripReaderTest.html");
  let text = read_string(HTMLStripCharFilter::new(StringReader::new(input)))?;
  // Spot-check the sample page, including the text at both ends.
  assert!(!text.contains("&lt;"));
  assert!(!text.contains("forrest") && !text.contains("Forrest"));
  assert!(text.trim().starts_with("Welcome to Solr"));
  assert!(text.trim().ends_with("Foundation."));
  Ok(())
}

#[test]
fn test_ms_word14_generated_html() -> Result<()> {
  let input = String::from_utf8_lossy(include_bytes!("MS-Word 14 generated.htm"));
  let text = read_string(HTMLStripCharFilter::new(StringReader::new(input)))?;
  // Ignore surrounding whitespace when comparing the text extracted from Word HTML.
  assert_eq!("This is a test", text.trim());
  Ok(())
}

#[test]
fn test_gamma() -> Result<()> {
  assert_html_strips_to("&Gamma;", "Γ", &["reserved"])
}

#[test]
fn test_entities() -> Result<()> {
  let test = "&nbsp; &lt;foo&gt; &Uuml;bermensch &#61; &Gamma; bar &#x393;";
  let gold = "  <foo> Übermensch = Γ bar Γ";
  assert_html_strips_to(test, gold, &["reserved"])?;
  Ok(())
}

#[test]
fn test_more_entities() -> Result<()> {
  let test = "&nbsp; &lt;junk/&gt; &nbsp; &#33; &#64; and &#8217;";
  let gold = "  <junk/>   ! @ and ’";
  assert_html_strips_to(test, gold, &["reserved"])?;
  Ok(())
}

#[test]
fn test_reserved() -> Result<()> {
  let test =
    "aaa bbb <reserved ccc=\"ddddd\"> eeee </reserved> ffff <reserved ggg=\"hhhh\"/> <other/>";
  let set = HashSet::from(["reserved".to_owned()]);
  let result = read_string(HTMLStripCharFilter::with_escaped_tags(
    StringReader::new(test),
    &set,
  ))?;
  assert_eq!(result.find("reserved"), Some(9));
  assert_eq!(result[15..].find("reserved").map(|i| i + 15), Some(38));
  assert_eq!(result[41..].find("reserved").map(|i| i + 41), Some(54));
  assert!(!result.contains("other"));
  Ok(())
}

#[test]
fn test_malformed_html() -> Result<()> {
  let test_gold = [
    ("a <a hr<ef=aa<a>> </close</a>", "a <a hr<ef=aa> </close"),
    (
      "<a href=http://dmoz.org/cgi-bin/add.cgi?where=/arts/\" class=lu style=\"font-size: 9px\" target=dmoz>Submit a Site</a>",
      "Submit a Site",
    ),
    (
      "<a href=javascript:ioSwitch('p8','http://www.csmonitor.com/') title=expand id=e8 class=expanded rel=http://www.csmonitor.com/>Christian Science",
      "Christian Science",
    ),
    (
      "<link rel=\"alternate\" type=\"application/rss+xml\" title=\"San Francisco \" 2008 RSS Feed\" href=\"http://2008.sf.wordcamp.org/feed/\" />",
      "\n",
    ),
    (
      "<a href=\" http://www.surgery4was.happyhost.org/video-of-arthroscopic-knee-surgery symptoms.html, heat congestive heart failure <a href=\" http://www.symptoms1bad.happyhost.org/canine",
      "<a href=\" http://www.surgery4was.happyhost.org/video-of-arthroscopic-knee-surgery symptoms.html, heat congestive heart failure <a href=\" http://www.symptoms1bad.happyhost.org/canine",
    ),
    (
      "<a href=\"http://ucblibraries.colorado.edu/how/index.htm\"class=\"pageNavAreaText\">",
      "",
    ),
    (
      "<link title=\"^\\\" 21Sta's Blog\" rel=\"search\"  type=\"application/opensearchdescription+xml\"  href=\"http://21sta.com/blog/inc/opensearch.php\" />",
      "\n",
    ),
    (
      "<a href=\"#postcomment\" title=\"\"Leave a comment\";\">?",
      "?",
    ),
    (
      "<a href='/modern-furniture'   ' id='21txt' class='offtab'   onMouseout=\"this.className='offtab';  return true;\" onMouseover=\"this.className='ontab';  return true;\">",
      "",
    ),
    (
      "<a href='http://alievi.wordpress.com/category/01-todos-posts/' style='font-size: 275%; padding: 1px; margin: 1px;' title='01 - Todos Post's (83)'>",
      "",
    ),
    // A second opening angle bracket before the end of the tag interrupts recognition.
    (
      "The <a href=<a href=\"http://www.advancedmd.com>medical\">http://www.advancedmd.com>medical</a> practice software</a>",
      "The <a href=http://www.advancedmd.com>medical practice software",
    ),
    (
      "<a href=\"node/21426\" class=\"clipTitle2\" title=\"Levi.com/BMX 2008 Clip of the Week 29 \"Morgan Wade Leftover Clips\"\">Levi.com/BMX 2008 Clip of the Week 29...",
      "Levi.com/BMX 2008 Clip of the Week 29...",
    ),
    (
      "<a href=\"printer_friendly.php?branch=&year=&submit=go&screen=\";\">Printer Friendly",
      "Printer Friendly",
    ),
    (
      "<a href=#\" ondragstart=\"return false\" onclick=\"window.external.AddFavorite('http://www.amazingtextures.com', 'Amazing Textures');return false\" onmouseover=\"window.status='Add to Favorites';return true\">Add to Favorites",
      "Add to Favorites",
    ),
    (
      "<a href=\"../at_home/at_home_search.html\"../_home/at_home_search.html\">At",
      "At",
    ),
    (
      "E-mail: <a href=\"\"mailto:XXXXXX@example.com\" \">XXXXXX@example.com </a>",
      "E-mail: XXXXXX@example.com ",
    ),
    (
      "<li class=\"farsi\"><a title=\"A'13?\" alt=\"A'13?\" href=\"http://www.america.gov/persian\" alt=\"\" name=\"A'13?\"A'13? title=\"A'13?\">A'13?</a></li>",
      "\nA'13?\n",
    ),
    (
      "<li><a href=\"#28\" title=\"Hubert \"Geese\" Ausby\">Hubert \"Geese\" Ausby</a></li>",
      "\nHubert \"Geese\" Ausby\n",
    ),
    ("<href=\"http://anbportal.com/mms/login.asp\">", "\n"),
    ("<a href=\"", "<a href=\""),
    ("<a href=\">", ""),
    (
      "<a rel=\"nofollow\" href=\"http://anissanina31.skyrock.com/1895039493-Hi-tout-le-monde.html\" title=\" Hi, tout le monde !>#</a>",
      "#",
    ),
    (
      "<a href=\"http://annunciharleydavidsonusate.myblog.it/\" title=\"Annunci Moto e Accessori Harley Davidson\" target=\"_blank\"><img src=\"http://annunciharleydavidsonusate.myblog.it/images/Antipixel.gif\" /></a>",
      "",
    ),
    (
      "<a href=\"video/addvideo&v=120838887181\" onClick=\"return confirm('Are you sure you want  add this video to your profile? If it exists some video in your profile will be overlapped by this video!!')\" \" onmouseover=\"this.className='border2'\" onmouseout=\"this.className=''\">",
      "",
    ),
    ("<a href=#Services & Support>", ""),
    // Angle brackets in a quoted event handler belong to the attribute value.
    (
      "<input type=\"image\" src=\"http://apologyindex.com/ThemeFiles/83401-72905/images/btn_search.gif\"value=\"Search\" name=\"Search\" alt=\"Search\" class=\"searchimage\" onclick=\"incom ='&sc=' + document.getElementById('sel').value ; var dt ='&dt=' + document.getElementById('dt').value; var searchKeyword = document.getElementById('q').value ; searchKeyword = searchKeyword.replace(/\\s/g,''); if (searchKeyword.length < 3){alert('Nothing to search. Search keyword should contain atleast 3 chars.'); return false; } var al='&al=' +  document.getElementById('advancedlink').style.display ;  document.location.href='http://apologyindex.com/search.aspx?q=' + document.getElementById('q').value + incom + dt + al;\" />",
      "",
    ),
    (
      "<input type=\"image\" src=\"images/afbe.gif\" width=\"22\" height=\"22\"  hspace=\"4\" title=\"Add to Favorite\" alt=\"Add to Favorite\"onClick=\" if(window.sidebar){ window.sidebar.addPanel(document.title,location.href,''); }else if(window.external){ window.external.AddFavorite(location.href,document.title); }else if(window.opera&&window.print) { return true; }\">",
      "",
    ),
    (
      "<area shape=\"rect\" coords=\"12,153,115,305\" href=\"http://statenislandtalk.com/v-web/gallery/Osmundsen-family\"Art's Norwegian Roots in Rogaland\">",
      "\n",
    ),
    (
      "<a rel=\"nofollow\" href=\"http://arth26.skyrock.com/660188240-bonzai.html\" title=\"bonza>#",
      "#",
    ),
    ("<a href=  >", ""),
    ("<ahref=http:..", "<ahref=http:.."),
    ("<ahref=http:..>", "\n"),
    ("<ahref=\"http://aseigo.bddf.ca/cms/1025\">A", "\nA"),
    (
      "<a href=\"javascript:calendar_window=window.open('/calendar.aspx?formname=frmCalendar.txtDate','calendar_window','width=154,height=188');calendar_window.focus()\">",
      "",
    ),
    (
      "<a href=\"/applications/defenseaerospace/19+rackmounts\" title=\"19\" Rackmounts\">",
      "",
    ),
    (
      "<a href=http://www.azimprimerie.fr/flash/backup/lewes-zip-code/savage-model-110-manual.html title=savage model 110 manual rel=dofollow>",
      "",
    ),
    (
      "<a class=\"at\" name=\"Lamborghini  href=\"http://lamborghini.coolbegin.com\">Lamborghini /a>",
      "Lamborghini /a>",
    ),
    (
      "<A href='newslink.php?news_link=http%3A%2F%2Fwww.worldnetdaily.com%2Findex.php%3Ffa%3DPAGE.view%26pageId%3D85729&news_title=Florida QB makes 'John 3:16' hottest Google search Tebow inscribed Bible reference on eye black for championship game' TARGET=_blank>",
      "",
    ),
    ("<a href=/myspace !style='color:#993333'>", ""),
    ("<meta name=3DProgId content=3DExcel.Sheet>", "\n"),
    (
      "<link id=3D\"shLink\" href=3D\"PSABrKelly-BADMINTONCupResults08FINAL2008_09_19=_files/sheet004.htm\">",
      "\n",
    ),
    ("<td bgcolor=3D\"#FFFFFF\" nowrap>", "\n"),
    (
      "<a href=\"http://basnect.info/usersearch/\"predicciones-mundiales-2009\".html\">\"predicciones mundiales 2009\"</a>",
      "\"predicciones mundiales 2009\"",
    ),
    (
      "<a class=\"comment-link\" href=\"https://www.blogger.com/comment.g?blogID=19402125&postID=114070605958684588\"location.href=https://www.blogger.com/comment.g?blogID=19402125&postID=114070605958684588;>",
      "",
    ),
    (
      "<a href = \"/videos/Bishop\"/\" title = \"click to see more Bishop\" videos\">Bishop\"</a>",
      "Bishop\"",
    ),
    (
      "<a href=\"http://bhaa.ie/calendar/event.php?eid=20081203150127531\"\">BHAA Eircom 2 &amp; 5 miles CC combined start</a>",
      "BHAA Eircom 2 & 5 miles CC combined start",
    ),
    (
      "<a href=\"http://people.tribe.net/wolfmana\" onClick='setClick(\"Application[tribe].Person[bb7df210-9dc0-478c-917f-436b896bcb79]\")'\" title=\"Mana\">",
      "",
    ),
    (
      "<a  href=\"http://blog.edu-cyberpg.com/ct.ashx?id=6143c528-080c-4bb2-b765-5ec56c8256d3&url=http%3a%2f%2fwww.gsa.ac.uk%2fmackintoshsketchbook%2f\"\" eudora=\"autourl\">",
      "",
    ),
    // LUCENE-10520. HTML5 permits angle brackets within quoted attribute values.
    ("<input type=\"text\" value=\"<search here>\">", ""),
    ("<input type=\"text\" value=\"<search here\">", ""),
    ("<input type=\"text\" value=\"search here>\">", ""),
    // The same applies to the literal brackets in the onFocus handler.
    (
      "<input type=\"text\" value=\"&lt;search here&gt;\" onFocus=\"this.value='<search here>'\">",
      "",
    ),
    (
      "<![if ! IE]>\n<link href=\"http://i.deviantart.com/icons/favicon.png\" rel=\"shortcut icon\"/>\n<![endif]>",
      "\n\n\n",
    ),
    (
      "<![if supportMisalignedColumns]>\n<tr height=0 style='display:none'>\n<td width=64 style='width:48pt'></td>\n</tr>\n<![endif]>",
      "\n\n\n\n\n\n\n\n",
    ),
  ];
  for (input, gold) in test_gold {
    assert_html_strips_to(input, gold, &[])?;
  }
  Ok(())
}

#[test]
fn test_buffer_overflow() -> Result<()> {
  let size = get_initial_buffer_size();
  let mut test = String::with_capacity(size + 50);
  // Force lookahead past the initial buffer while testing a possible processing instruction.
  test.push_str("ah<?> ??????");
  append_chars(&mut test, size + 500);
  // Pass the text through two readers to exercise buffered reads of the first filter.
  let reader = HTMLStripCharFilter::new(StringReader::new(test.as_str()));
  assert_eq!(test, read_string(HTMLStripCharFilter::new(reader))?);
  test.clear();
  // A comment can span multiple refills while the scanner looks ahead for its terminator.
  test.push_str("<!--");
  append_chars(&mut test, 3 * size + 500);
  test.push_str("-->foo");
  assert_html_strips_to(&test, "foo", &[])?;
  test.clear();
  // Put the end of a processing instruction beyond the first buffer.
  test.push_str("<?");
  append_chars(&mut test, size + 500);
  test.push_str("?>");
  assert_html_strips_to(&test, "", &[])?;
  test.clear();
  test.push_str("<b ");
  append_chars(&mut test, size + 500);
  test.push_str("/>");
  assert_html_strips_to(&test, "", &[])
}
fn append_chars(s: &mut String, n: usize) {
  for _ in 0..n / 2 {
    s.push_str("a ");
  }
}

#[test]
fn test_comment() -> Result<()> {
  assert_html_strips_to("<!--- three dashes, still a valid comment ---> ", " ", &[])?;
  // Whitespace between the exclamation mark and dashes prevents comment recognition.
  assert_html_strips_to("<! -- blah > ", " ", &[])?;
  let mut test = String::from("<!--");
  append_chars(&mut test, random().random_range(0..=1000));
  assert_html_strips_to(&test, "", &[])
}
fn do_test_offsets(input: &str) -> Result<()> {
  let mut reader = HTMLStripCharFilter::new(StringReader::new(input));
  // Track positions in the filtered text and the original ASCII input separately.
  let mut off = 0;
  let mut positions = input.match_indices('X');
  loop {
    let ch = reader.read()?;
    if ch == -1 {
      break;
    }
    let corrected = reader.correct_offset(off);
    if ch == 'X' as i32 {
      assert_eq!(positions.next().unwrap().0 as i32, corrected);
    }
    off += 1;
  }
  Ok(())
}

#[test]
fn test_offsets() -> Result<()> {
  do_test_offsets("hello <p> X<p> how <p>X are you")?;
  do_test_offsets("X &amp; X &#40; X &lt; &gt; X")?;
  // Exercise backtracking when possible tags and character references fail to match.
  do_test_offsets("X < &zz >X &# < X > < &l > &g < X")
}
fn assert_legal_offsets(input: &str) -> Result<()> {
  let length = input.encode_utf16().count() as i32;
  let mut reader = HTMLStripCharFilter::new(StringReader::new(input));
  let mut off = 0;
  while reader.read()? != -1 {
    let correction = reader.correct_offset(off);
    assert!(
      correction <= length,
      "invalid offset correction {off} -> {correction} for doc of length {length}"
    );
    off += 1;
  }
  Ok(())
}

#[test]
fn test_legal_offsets() -> Result<()> {
  assert_legal_offsets("hello world")?;
  assert_legal_offsets("hello &#x world")
}

#[test]
fn test_random() -> Result<()> {
  let a = Arc::new(new_test_analyzer());
  check_random_data(&mut random(), &a, random_multiplier() * 1000, 20)?;
  Arc::into_inner(a).expect("released analyzer").close()
}

#[test]
fn test_random_huge_strings() -> Result<()> {
  let a = Arc::new(new_test_analyzer());
  check_random_data(&mut random(), &a, random_multiplier() * 100, 8192)?;
  Arc::into_inner(a).expect("released analyzer").close()
}

#[test]
fn test_close_br() -> Result<()> {
  let mut a = new_test_analyzer();
  let mut rng = random();
  let use_char_filter = rng.random();
  check_analysis_consistency1(&mut rng, &a, use_char_filter, " Secretary)</br> [[M")?;
  a.close()
}

#[test]
fn test_server_side_includes() -> Result<()> {
  let test = "one<img src=\"image.png\"\n alt =  \"Alt: <!--#echo var='${IMAGE_CAPTION:<!--comment-->\\'Comment\\'}'  -->\"\n\n title=\"Title: <!--#echo var=\"IMAGE_CAPTION\"-->\">two";
  let gold = "onetwo";
  assert_html_strips_to(test, gold, &[])?;
  let test = "one<script><!-- <!--#config comment=\"<!-- \\\"comment\\\"-->\"--> --></script>two";
  let gold = "one\ntwo";
  assert_html_strips_to(test, gold, &[])?;
  Ok(())
}

#[test]
fn test_script_quotes() -> Result<()> {
  let test =
    "one<script attr= bare><!-- action('<!-- comment -->', \"\\\"-->\\\"\"); --></script>two";
  let gold = "one\ntwo";
  assert_html_strips_to(test, gold, &[])?;
  let test = "hello<script><!-- f('<!--internal--></script>'); --></script>";
  let gold = "hello\n";
  assert_html_strips_to(test, gold, &[])?;
  Ok(())
}

#[test]
fn test_escape_script() -> Result<()> {
  let test = "one<script no-value-attr>callSomeMethod();</script>two";
  let gold = "one<script no-value-attr></script>two";
  assert_html_strips_to(test, gold, &["SCRIPT"])?;
  Ok(())
}

#[test]
fn test_style() -> Result<()> {
  let test = "one<style type=\"text/css\">\n<!--\n@import url('http://www.lasletrasdecanciones.com/css.css');\n-->\n</style>two";
  let gold = "one\ntwo";
  assert_html_strips_to(test, gold, &[])?;
  Ok(())
}

#[test]
fn test_escape_style() -> Result<()> {
  let test = "one<style type=\"text/css\"> body,font,a { font-family:arial; } </style>two";
  let gold = "one<style type=\"text/css\"></style>two";
  assert_html_strips_to(test, gold, &["STYLE"])?;
  Ok(())
}

#[test]
fn test_br() -> Result<()> {
  let test_gold = [
    ("one<BR />two<br>three", "one\ntwo\nthree"),
    ("one<BR some stuff here too>two</BR>", "one\ntwo\n"),
  ];
  for (input, gold) in test_gold {
    assert_html_strips_to(input, gold, &[])?;
  }
  Ok(())
}

#[test]
fn test_escape_br() -> Result<()> {
  let test = "one<BR class='whatever'>two</\nBR\n>";
  let gold = "one<BR class='whatever'>two</\nBR\n>";
  assert_html_strips_to(test, gold, &["BR"])?;
  Ok(())
}

#[test]
fn test_inline_tags_no_space() -> Result<()> {
  let test = "one<sPAn class=\"invisible\">two<sup>2<sup>e</sup></sup>.</SpaN>three";
  let gold = "onetwo2e.three";
  assert_html_strips_to(test, gold, &[])?;
  Ok(())
}

#[test]
fn test_cdata() -> Result<()> {
  let mut rng = random();
  let mut htmlish = || {
    // Keep the generated declaration open and prevent its prefix from starting a comment.
    let text = TestUtil::random_htmlish_string(&mut rng, 100).replace('>', " ");
    if let Some(tail) = text.strip_prefix("--") {
      format!("__{tail}")
    } else {
      text
    }
  };
  let closed = format!("<!{}-[CDATA[&]]>", htmlish());
  let unclosed = format!("<!{}-[CDATA[", htmlish());
  let test_gold = [
    (
      "one<![CDATA[<one><two>three<four></four></two></one>]]>two",
      "one<one><two>three<four></four></two></one>two",
    ),
    (
      "one<![CDATA[two<![CDATA[three]]]]><![CDATA[>four]]>five",
      "onetwo<![CDATA[three]]>fourfive",
    ),
    ("<! [CDATA[&]]>", ""),
    ("<! [CDATA[&] ] >", ""),
    ("<! [CDATA[&]]", "<! [CDATA[&]]"),
    ("<! [CDATA[&]]>", ""),
    ("<! [CDATA[&] ] >", ""),
    ("<! [CDATA[&] ] ", "<! [CDATA[&] ] "),
    (closed.as_str(), ""),
    ("<![CDATA[", ""),
    ("<![CDATA[<br>", "<br>"),
    ("<![CDATA[<br>]]", "<br>]]"),
    ("<![CDATA[<br>]]>", "<br>"),
    ("<![CDATA[<br>] ] >", "<br>] ] >"),
    ("<![CDATA[<br>] ] >", "<br>] ] >"),
    // An unterminated declaration that did not enter CDATA is returned verbatim.
    ("<! [CDATA[", "<! [CDATA["),
    (unclosed.as_str(), unclosed.as_str()),
  ];
  for (input, gold) in test_gold {
    assert_html_strips_to(input, gold, &[])?;
  }
  Ok(())
}

#[test]
fn test_unclosed_angle_bang() -> Result<()> {
  // Preserve all input after an unclosed declaration opener.
  assert_html_strips_to("<![endif]", "<![endif]", &[])
}

#[test]
fn test_uppercase_character_entity_variants() -> Result<()> {
  let test = " &QUOT;-&COPY;&GT;>&LT;<&REG;&AMP;";
  let gold = " \"-©>><<®&";
  assert_html_strips_to(test, gold, &[])?;
  Ok(())
}

#[test]
fn test_ms_word_malformed_processing_instruction() -> Result<()> {
  let test = "one<?xml:namespace prefix = o ns = \"urn:schemas-microsoft-com:office:office\" />two";
  let gold = "onetwo";
  assert_html_strips_to(test, gold, &[])?;
  Ok(())
}

#[test]
fn test_supplementary_chars_in_tags() -> Result<()> {
  let test =
    "one<𩬅艱鍟䇹愯瀛>two<瀛愯𩬅>three 瀛愯𩬅</瀛愯𩬅>four</𩬅艱鍟䇹愯瀛>five<𠀀𠀀>six<𠀀𠀀/>seven";
  let gold = "one\ntwo\nthree 瀛愯𩬅\nfour\nfive\nsix\nseven";
  assert_html_strips_to(test, gold, &[])?;
  Ok(())
}

#[test]
fn test_random_broken_html() -> Result<()> {
  let mut rng = random();
  let text = TestUtil::random_htmlish_string(&mut rng, 10000);
  let mut a = new_test_analyzer();
  let use_char_filter = rng.random();
  check_analysis_consistency1(&mut rng, &a, use_char_filter, &text)?;
  a.close()
}

#[test]
fn test_random_text() -> Result<()> {
  let mut text = String::new();
  let mut rng = random();
  let num_words = rng.random_range(10..=10000);
  // Three of the five choices use simple text. The others exercise different Unicode
  // distributions.
  let kind = rng.random_range(0..=4);
  for _ in 0..num_words {
    let word = if kind == 0 {
      TestUtil::random_unicode_string_with_len(&mut rng, 20)
    } else if kind == 1 {
      TestUtil::random_realistic_unicode_string_range(&mut rng, 3, 20)
    } else {
      TestUtil::random_simple_string(&mut rng)
    };
    text.push_str(&word);
    text.push(' ');
  }
  let mut reader = HTMLStripCharFilter::new(StringReader::new(text));
  while reader.read()? != -1 {}
  Ok(())
}

#[test]
fn test_utf16_surrogates() -> Result<()> {
  let mut a = new_test_analyzer();
  let mut rng = random();
  // A high and low surrogate in adjacent numeric references form one scalar, even with different
  // radices.
  assert_analyzes_to6(
    &mut rng,
    &a,
    " one two &#xD86C;&#XdC01;three",
    &["one", "two", "𫀁three"],
  )?;
  assert_analyzes_to6(&mut rng, &a, " &#55404;&#XdC01;", &["𫀁"])?;
  assert_analyzes_to6(&mut rng, &a, " &#xD86C;&#56321;", &["𫀁"])?;
  assert_analyzes_to6(&mut rng, &a, " &#55404;&#56321;", &["𫀁"])?;
  // Replace the unpaired half of an invalid pair while preserving the adjacent scalar.
  assert_analyzes_to6(&mut rng, &a, " &#55404;&#57999;", &["�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#xD86C;&#57999;", &["�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#55002;&#XdC01;", &["훚�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#55002;&#56321;", &["훚�"])?;
  // A lone high surrogate decodes to the replacement character. Before a tag, a reference missing
  // its semicolon stays literal.
  assert_analyzes_to6(&mut rng, &a, " &#Xd921;", &["�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#Xd921", &["�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#Xd921<br>", &["&#Xd921"])?;
  assert_analyzes_to6(&mut rng, &a, " &#55528;", &["�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#55528", &["�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#55528<br>", &["&#55528"])?;
  // Check the same cases for an unpaired low surrogate.
  assert_analyzes_to6(&mut rng, &a, " &#xdfdb;", &["�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#xdfdb", &["�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#xdfdb<br>", &["&#xdfdb"])?;
  assert_analyzes_to6(&mut rng, &a, " &#57209;", &["�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#57209", &["�"])?;
  assert_analyzes_to6(&mut rng, &a, " &#57209<br>", &["&#57209"])?;
  a.close()
}

// Regression for Lucene issue #11556. Angle brackets inside quoted attribute values must not
// change where a tag ends.
#[test]
fn test_for_issue10520() -> Result<()> {
  let test = "<!DOCTYPE html><html lang=\"en\"><head><title>Test</title></head><body><p class=\"foo>bar\" id=\"baz\">Some text.</p></body></html>";
  let mut filter = HTMLStripCharFilter::new(StringReader::new(test));
  let mut result = String::new();
  let mut buf = ['\0'; 8192];
  loop {
    let count = filter.read_buf(&mut buf)?;
    if count < 0 {
      break;
    }
    result.extend(&buf[..count as usize]);
  }
  assert_eq!("Test\n\n\n\nSome text.", result.trim());
  Ok(())
}

fn assert_html_strips_to(input: &str, gold: &str, escaped_tags: &[&str]) -> Result<()> {
  let reader = StringReader::new(input);
  let filter = if escaped_tags.is_empty() {
    HTMLStripCharFilter::new(reader)
  } else {
    let tags = escaped_tags.iter().map(|s| s.to_string()).collect();
    HTMLStripCharFilter::with_escaped_tags(reader, &tags)
  };
  assert_eq!(gold, read_string(filter)?, "input {input:?}");
  Ok(())
}

fn read_string<R: Reader>(mut reader: R) -> Result<String> {
  let mut text = String::new();
  loop {
    let ch = reader.read()?;
    if ch < 0 {
      break;
    }
    text.push(char::from_u32(ch as u32).expect("Unicode scalar"));
  }
  Ok(text)
}
