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

use crate::core::util::error::lucene_error::Result;
use crate::queries::intervals::{Intervals, IntervalsSourceEnum};
#[allow(dead_code)] // for quick search
struct TestDisjunctionRewrites;

#[test]
fn test_disjunction_suffix() -> Result<()> {
  // BLOCK(a,or(b, BLOCK(b, c))) => or(BLOCK(a, b), BLOCK(a, b, c))
  let actual = Intervals::phrase([
    Intervals::term("a").into(),
    Intervals::or([
      Intervals::term("b").into(),
      Intervals::phrase_terms(["b", "c"])?,
    ]),
  ])?;
  let expected = Intervals::or([
    Intervals::phrase_terms(["a", "b"])?,
    Intervals::phrase_terms(["a", "b", "c"])?,
  ]);
  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_phrase_disjunction_with_different_length_clauses() -> Result<()> {
  // BLOCK(a, or(b, BLOCK(b, c)), d) => or(BLOCK(a, b, d), BLOCK(a, b, c, d))

  let actual = Intervals::phrase([
    Intervals::term("a").into(),
    Intervals::or([
      Intervals::term("b").into(),
      Intervals::phrase([Intervals::term("b"), Intervals::term("c")])?,
    ]),
    Intervals::term("d").into(),
  ])?;

  let expected = Intervals::or([
    Intervals::phrase_terms(["a", "b", "d"])?,
    Intervals::phrase_terms(["a", "b", "c", "d"])?,
  ]);

  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_phrase_disjunction_with_nested_different_length_clauses() -> Result<()> {
  // BLOCK(a, or(ORDERED(or(b, c), d), b, p, q), f, g)
  //  => or(BLOCK(a, or(b, p, q), f, g), BLOCK(a, ORDERED(or(b, c), d), f, g))

  let expected = Intervals::or([
    Intervals::phrase([
      Intervals::term("a").into(),
      Intervals::or([
        Intervals::term("b"),
        Intervals::term("p"),
        Intervals::term("q"),
      ]),
      Intervals::term("f").into(),
      Intervals::term("g").into(),
    ])?,
    Intervals::phrase([
      Intervals::term("a").into(),
      Intervals::ordered([
        Intervals::or([Intervals::term("b"), Intervals::term("c")]),
        Intervals::term("d").into(),
      ])?,
      Intervals::term("f").into(),
      Intervals::term("g").into(),
    ])?,
  ]);

  let actual = Intervals::phrase([
    Intervals::term("a").into(),
    Intervals::or([
      Intervals::ordered([
        Intervals::or([Intervals::term("b"), Intervals::term("c")]),
        Intervals::term("d").into(),
      ])?,
      Intervals::term("b").into(),
      Intervals::term("p").into(),
      Intervals::term("q").into(),
    ]),
    Intervals::term("f").into(),
    Intervals::term("g").into(),
  ])?;

  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_disjunction_rewrite_preserves_filters() -> Result<()> {
  // BLOCK(a, MAXGAPS/3(OR(BLOCK(a, b), BLOCK(c, d))), c)
  // => or(BLOCK(a, MAXGAPS/3(BLOCK(a, b)), c), BLOCK(a, MAXGAPS/3(BLOCK(c, d)), c))

  let actual = Intervals::phrase([
    Intervals::term("a").into(),
    Intervals::maxgaps(
      3,
      Intervals::or([
        Intervals::phrase_terms(["a", "b"])?,
        Intervals::phrase_terms(["c", "d"])?,
      ]),
    )?,
    Intervals::term("c").into(),
  ])?;

  let expected = Intervals::or([
    Intervals::phrase([
      Intervals::term("a").into(),
      Intervals::maxgaps(3, Intervals::phrase_terms(["a", "b"])?)?,
      Intervals::term("c").into(),
    ])?,
    Intervals::phrase([
      Intervals::term("a").into(),
      Intervals::maxgaps(3, Intervals::phrase_terms(["c", "d"])?)?,
      Intervals::term("c").into(),
    ])?,
  ]);

  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_nested_max_gaps() -> Result<()> {
  // MAXGAPS/3(ORDERED(MAXGAPS/4(ORDERED(a, or(b, BLOCK(c, d)))), e)
  // => or(MAXGAPS/3(ORDERED(MAXGAPS/4(ORDERED(a, b)), e)), MAXGAPS/3(ORDERED(MAXGAPS/4(ORDERED(a,
  // BLOCK(c, d))), e)))
  let actual = Intervals::maxgaps(
    3,
    Intervals::ordered([
      Intervals::maxgaps(
        4,
        Intervals::ordered([
          Intervals::term("a").into(),
          Intervals::or([
            Intervals::term("b").into(),
            Intervals::phrase_terms(["c", "d"])?,
          ]),
        ])?,
      )?,
      Intervals::term("e").into(),
    ])?,
  )?;
  let expected = Intervals::or([
    Intervals::maxgaps(
      3,
      Intervals::ordered([
        Intervals::maxgaps(
          4,
          Intervals::ordered([Intervals::term("a"), Intervals::term("b")])?,
        )?,
        Intervals::term("e").into(),
      ])?,
    )?,
    Intervals::maxgaps(
      3,
      Intervals::ordered([
        Intervals::maxgaps(
          4,
          Intervals::ordered([
            Intervals::term("a").into(),
            Intervals::phrase_terms(["c", "d"])?,
          ])?,
        )?,
        Intervals::term("e").into(),
      ])?,
    )?,
  ]);
  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_nested_max_width() -> Result<()> {
  // maxwidth does not automatically pull up disjunctions at construction time, so we need to
  // check
  // that it does the right thing if wrapped by something that does need exact internal accounting
  // PHRASE(a, MAXWIDTH(4, OR(ORDERED(b, c), ORDERED(d, e))), f)
  // => or(PHRASE(a, MAXWIDTH(4, ORDERED(b, c)), f), PHRASE(a, MAXWIDTH(4, ORDERED(d, e)), f))
  let actual = Intervals::phrase([
    IntervalsSourceEnum::from(Intervals::term("a")),
    Intervals::maxwidth(
      4,
      Intervals::or([
        Intervals::ordered([Intervals::term("b"), Intervals::term("c")])?,
        Intervals::ordered([Intervals::term("d"), Intervals::term("e")])?,
      ]),
    )
    .into(),
    Intervals::term("f").into(),
  ])?;
  let expected = Intervals::or([
    Intervals::phrase([
      IntervalsSourceEnum::from(Intervals::term("a")),
      Intervals::maxwidth(
        4,
        Intervals::ordered([Intervals::term("b"), Intervals::term("c")])?,
      )
      .into(),
      Intervals::term("f").into(),
    ])?,
    Intervals::phrase([
      IntervalsSourceEnum::from(Intervals::term("a")),
      Intervals::maxwidth(
        4,
        Intervals::ordered([Intervals::term("d"), Intervals::term("e")])?,
      )
      .into(),
      Intervals::term("f").into(),
    ])?,
  ]);
  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_nested_fix_field() -> Result<()> {
  // PHRASE(a, FIXFIELD(field, or(PHRASE(a, b), b)), c)
  // => or(PHRASE(a, FIXFIELD(PHRASE(a, b)), c), PHRASE(a, FIXFIELD(b), c))
  let actual = Intervals::phrase([
    IntervalsSourceEnum::from(Intervals::term("a")),
    Intervals::fix_field(
      "field",
      Intervals::or([
        Intervals::phrase_terms(["a", "b"])?,
        Intervals::term("b").into(),
      ]),
    )
    .into(),
    Intervals::term("c").into(),
  ])?;
  let expected = Intervals::or([
    Intervals::phrase([
      IntervalsSourceEnum::from(Intervals::term("a")),
      Intervals::fix_field("field", Intervals::phrase_terms(["a", "b"])?).into(),
      Intervals::term("c").into(),
    ])?,
    Intervals::phrase([
      IntervalsSourceEnum::from(Intervals::term("a")),
      Intervals::fix_field("field", Intervals::term("b")).into(),
      Intervals::term("c").into(),
    ])?,
  ]);
  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_contained_by() -> Result<()> {
  // the 'big' interval should not be minimized, the 'small' one should be
  // CONTAINED_BY(or("s", BLOCK("s", "t")), MAXGAPS/4(or(ORDERED("a", "b"), ORDERED("c", "d"))))
  // => or(CONTAINED_BY(or("s", BLOCK("s", "t")), MAXGAPS/4(ORDERED("a", "b"))),
  //       CONTAINED_BY(or("s", BLOCK("s", "t")), MAXGAPS/4(ORDERED("c", "d"))))
  let actual = Intervals::contained_by(
    Intervals::or([
      Intervals::term("s").into(),
      Intervals::phrase_terms(["s", "t"])?,
    ]),
    Intervals::maxgaps(
      4,
      Intervals::or([
        Intervals::ordered([Intervals::term("a"), Intervals::term("b")])?,
        Intervals::ordered([Intervals::term("c"), Intervals::term("d")])?,
      ]),
    )?,
  )?;
  let expected = Intervals::or([
    Intervals::contained_by(
      Intervals::or([
        Intervals::term("s").into(),
        Intervals::phrase_terms(["s", "t"])?,
      ]),
      Intervals::maxgaps(
        4,
        Intervals::ordered([Intervals::term("a"), Intervals::term("b")])?,
      )?,
    )?,
    Intervals::contained_by(
      Intervals::or([
        Intervals::term("s").into(),
        Intervals::phrase_terms(["s", "t"])?,
      ]),
      Intervals::maxgaps(
        4,
        Intervals::ordered([Intervals::term("c"), Intervals::term("d")])?,
      )?,
    )?,
  ]);
  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_containing() -> Result<()> {
  // the 'big' interval should not be minimized, the 'small' one should be
  // CONTAINING(MAXGAPS/4(or(ORDERED("a", "b"), ORDERED("c", "d"))), or("s", BLOCK("s", "t")))
  // => or(CONTAINING(MAXGAPS/4(ORDERED("a", "b")), or("s", BLOCK("s", "t"))),
  //       CONTAINING(MAXGAPS/4(ORDERED("c", "d")), or("s", BLOCK("s", "t"))))
  let actual = Intervals::containing(
    Intervals::maxgaps(
      4,
      Intervals::or([
        Intervals::ordered([Intervals::term("a"), Intervals::term("b")])?,
        Intervals::ordered([Intervals::term("c"), Intervals::term("d")])?,
      ]),
    )?,
    Intervals::or([
      Intervals::term("s").into(),
      Intervals::phrase_terms(["s", "t"])?,
    ]),
  )?;
  let expected = Intervals::or([
    Intervals::containing(
      Intervals::maxgaps(
        4,
        Intervals::ordered([Intervals::term("a"), Intervals::term("b")])?,
      )?,
      Intervals::or([
        Intervals::term("s").into(),
        Intervals::phrase_terms(["s", "t"])?,
      ]),
    )?,
    Intervals::containing(
      Intervals::maxgaps(
        4,
        Intervals::ordered([Intervals::term("c"), Intervals::term("d")])?,
      )?,
      Intervals::or([
        Intervals::term("s").into(),
        Intervals::phrase_terms(["s", "t"])?,
      ]),
    )?,
  ]);
  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_not_contained_by() -> Result<()> {
  // the 'big' interval should not be minimized, the 'small' one should be
  // NOT_CONTAINED_BY(or(BLOCK("a", "b"), "a"), or(BLOCK("c", "d"), "d"))
  // => or(NOT_CONTAINED_BY(or(BLOCK("a", "b"), "a"), BLOCK("c", "d"))),
  // NOT_CONTAINED_BY(or(BLOCK("a", "b"), "a"), "d"))
  let actual = Intervals::not_contained_by(
    Intervals::or([
      Intervals::phrase_terms(["a", "b"])?,
      Intervals::term("a").into(),
    ]),
    Intervals::or([
      Intervals::phrase_terms(["c", "d"])?,
      Intervals::term("d").into(),
    ]),
  )?;
  let expected = Intervals::or([
    Intervals::not_contained_by(
      Intervals::or([
        Intervals::phrase_terms(["a", "b"])?,
        Intervals::term("a").into(),
      ]),
      Intervals::phrase_terms(["c", "d"])?,
    )?,
    Intervals::not_contained_by(
      Intervals::or([
        Intervals::phrase_terms(["a", "b"])?,
        Intervals::term("a").into(),
      ]),
      Intervals::term("d"),
    )?,
  ]);
  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_not_containing() -> Result<()> {
  // the 'big' interval should not be minimized, the 'small' one should be
  // NOT_CONTAINING(or(BLOCK("a", "b"), "a"), or(BLOCK("c", "d"), "d"))
  // => or(NOT_CONTAINING(BLOCK("a", "b"), or(BLOCK("c", "d"), "d")), NOT_CONTAINING("a",
  // or(BLOCK("c", "d"), "d")))
  let actual = Intervals::not_containing(
    Intervals::or([
      Intervals::phrase_terms(["a", "b"])?,
      Intervals::term("a").into(),
    ]),
    Intervals::or([
      Intervals::phrase_terms(["c", "d"])?,
      Intervals::term("d").into(),
    ]),
  )?;
  let expected = Intervals::or([
    Intervals::not_containing(
      Intervals::phrase_terms(["a", "b"])?,
      Intervals::or([
        Intervals::phrase_terms(["c", "d"])?,
        Intervals::term("d").into(),
      ]),
    )?,
    Intervals::not_containing(
      Intervals::term("a"),
      Intervals::or([
        Intervals::phrase_terms(["c", "d"])?,
        Intervals::term("d").into(),
      ]),
    )?,
  ]);
  assert_eq!(expected, actual);
  Ok(())
}

#[test]
fn test_blocked_rewrites() -> Result<()> {
  let actual = Intervals::phrase([
    Intervals::term("a").into(),
    Intervals::or_with_rewrite(
      false,
      vec![
        Intervals::phrase_terms(["b", "c"])?,
        Intervals::term("c").into(),
      ],
    ),
  ])?;
  let if_rewritten = Intervals::or([
    Intervals::phrase_terms(["a", "b", "c"])?,
    Intervals::phrase_terms(["a", "c"])?,
  ]);
  assert_ne!(if_rewritten, actual);
  Ok(())
}
