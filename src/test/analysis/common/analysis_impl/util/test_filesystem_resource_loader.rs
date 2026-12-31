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
use crate::analysis::common::analysis_impl::util::filesystem_resource_loader::FilesystemResourceLoader;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::wordlist_loader::WordlistLoader;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::core::util::resource_loader::ResourceLoader;
use crate::test_framework::core::util::lucene_test_case::create_temp_dir_with_prefix;
use crate::test_framework::core::util::string_mock_resource_loader::StringMockResourceLoader;
use std::path::Path;

#[allow(dead_code)] // for quick search
struct TestFilesystemResourceLoader;

fn assert_not_found<L: ResourceLoader>(rl: &L) {
  // Opening a resource missing from both directories must return an I/O error.
  let Err(e) = rl.open_resource("this-directory-really-really-really-should-not-exist/foo/bar.txt")
  else {
    panic!("opened missing resource")
  };
  assert!(matches!(e.kind(), LuceneErrorKind::Io { .. }));
}

fn assert_classpath_delegation<L: ResourceLoader>(rl: &L) -> Result<()> {
  let mut set = CharArraySet::new(false);
  // Read the English stop list through the delegate when it is absent from the base directory.
  WordlistLoader::get_snowball_word_set(
    rl.open_resource("org/apache/lucene/analysis/snowball/english_stop.txt")?,
    &mut set,
  )?;
  assert!(set.contains_key_str("you"));
  Ok(())
}

#[test]
fn test_base_dir() -> Result<()> {
  let base = create_temp_dir_with_prefix("fsResourceLoaderBase")?;
  std::fs::write(base.path().join("template.txt"), "foobar\n")?;
  let resources = Path::new(file!())
    .parent()
    .expect("test resource directory");
  let rl = FilesystemResourceLoader::new(base.path(), resources)?;
  assert_eq!(
    "foobar",
    WordlistLoader::get_lines(rl.open_resource("template.txt")?)?[0]
  );
  // Same with full path name.
  let full_path = base.path().join("template.txt");
  assert_eq!(
    "foobar",
    WordlistLoader::get_lines(rl.open_resource(full_path.to_str().unwrap())?)?[0]
  );
  assert_classpath_delegation(&rl)?;
  assert_not_found(&rl);
  Ok(())
}

#[test]
fn test_delegation() -> Result<()> {
  let base = create_temp_dir_with_prefix("empty")?;
  let delegate = StringMockResourceLoader::new("foobar\n");
  let rl = FilesystemResourceLoader::new(base.path(), &delegate)?;
  assert_eq!(
    "foobar",
    WordlistLoader::get_lines(rl.open_resource("template.txt")?)?[0]
  );
  Ok(())
}
