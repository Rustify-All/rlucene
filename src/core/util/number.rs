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
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::CoreHelper;
use crate::impl_from_for_enum;
use num_bigint::BigInt;
use num_traits::ToPrimitive;

/// Computes the length with the rounding of JDK 23 Math.hypot (FdLibm.Hypot).
/// The order of the compensated products matters when quantizing line centroids.
pub(crate) fn java_hypot(x: f64, y: f64) -> f64 {
  let mut a = x.abs();
  let mut b = y.abs();
  if !a.is_finite() || !b.is_finite() {
    return if a.is_infinite() || b.is_infinite() {
      f64::INFINITY
    } else {
      a + b
    };
  }
  if b > a {
    std::mem::swap(&mut a, &mut b);
  }

  // Keep the exponent and upper 20 fraction bits for the magnitude test and split.
  let mut hi_a = a.to_bits() >> 32;
  let mut hi_b = b.to_bits() >> 32;
  if hi_a - hi_b > 60 << 20 {
    return a + b;
  }

  // Scale by exact powers of two so neither squaring nor splitting loses range.
  let power_of_two = |exp: i32| f64::from_bits(((exp + 1023) as u64) << 52);
  let mut scale = 0;
  if hi_a > (1023 + 500) << 20 {
    hi_a -= 600 << 20;
    hi_b -= 600 << 20;
    a *= power_of_two(-600);
    b *= power_of_two(-600);
    scale += 600;
  }
  if b < power_of_two(-500) {
    if b < f64::MIN_POSITIVE {
      if b == 0.0 {
        return a;
      }
      a *= power_of_two(1022);
      b *= power_of_two(1022);
      scale -= 1022;
    } else {
      hi_a += 600 << 20;
      hi_b += 600 << 20;
      a *= power_of_two(600);
      b *= power_of_two(600);
      scale -= 600;
    }
  }

  let difference = a - b;
  let squared = if difference > b {
    // Split a² into the square of its high part and the remaining product.
    let high = f64::from_bits(hi_a << 32);
    let low = a - high;
    high * high - (b * -b - low * (a + high))
  } else {
    // Use (a - b)² + 2ab when the operands are close.
    let b_high = f64::from_bits(hi_b << 32);
    let b_low = b - b_high;
    let twice_a_high = f64::from_bits((hi_a + (1 << 20)) << 32);
    let twice_a_low = (a + a) - twice_a_high;
    twice_a_high * b_high - (difference * -difference - (twice_a_high * b_low + twice_a_low * b))
  };
  let length = squared.sqrt();
  if scale != 0 {
    return power_of_two(scale) * length;
  }
  length
}

/// Computes the sine and cosine of a geographic angle with the rounding of the
/// JDK 23 x86-64 HotSpot Math.sin and Math.cos intrinsics. One bit in a projected
/// coordinate can change the normal of a plane through nearly coincident points.
pub(crate) fn java_sin_cos(angle: f64) -> (f64, f64) {
  use std::f64::consts::{FRAC_1_SQRT_2, PI};

  // Each table value serves as both sin(t) and cos(π/2 - t). Keep the
  // rounding error for addition, and split off an exact power of two for
  // multiplication by the reduced angle.
  #[derive(Clone, Copy)]
  struct Sample {
    hi: f64,
    lo: f64,
    scale: f64,
    offset: f64,
  }

  impl Sample {
    const fn new(hi: f64, lo: f64, scale: f64) -> Self {
      Self {
        hi,
        lo,
        scale,
        offset: (hi - scale) + lo,
      }
    }
  }

  // sin(kπ/32) for k = 0..16, rounded once for hi and again for the remainder.
  const QUARTER: [Sample; 17] = [
    Sample::new(0.0, 0.0, 0.0),
    Sample::new(0.0980171403295606, -1.634582362244256e-18, 0.125),
    Sample::new(0.19509032201612828, -7.991079068461731e-18, 0.25),
    Sample::new(0.2902846772544624, -1.892797870777425e-17, 0.25),
    Sample::new(0.3826834323650898, -1.0050772696461588e-17, 0.5),
    Sample::new(0.47139673682599764, 6.516678136069013e-18, 0.5),
    Sample::new(0.5555702330196022, 4.709410940561677e-17, 0.5),
    Sample::new(0.6343932841636455, 1.0420901929280035e-17, 0.5),
    Sample::new(FRAC_1_SQRT_2, -4.833646656726457e-17, 0.5),
    Sample::new(0.773010453362737, -3.256590703364977e-17, 1.0),
    Sample::new(0.8314696123025452, 1.4073856984728024e-18, 1.0),
    Sample::new(0.881921264348355, -1.9843248405890562e-17, 1.0),
    Sample::new(0.9238795325112867, 1.7645047084336677e-17, 1.0),
    Sample::new(0.9569403357322088, 4.05538698618757e-17, 1.0),
    Sample::new(0.9807852804032304, 1.8546939997825006e-17, 1.0),
    Sample::new(0.9951847266721969, -4.248691367830441e-17, 1.0),
    Sample::new(1.0, 0.0, 1.0),
  ];

  // GeoPoint checks the latitude and longitude after projection. Preserve
  // the existing behavior for non-finite and out-of-range arguments.
  if !(-PI..=PI).contains(&angle) {
    return (pxfm::f_sin(angle), pxfm::f_cos(angle));
  }

  // Reduce |angle| to nπ/32 + r + tail, with |r| ≤ π/64. Splitting π/32
  // keeps both leading products exact even near a quadrant boundary.
  let x = angle.abs();
  let n = (x * (32.0 / PI) + 0.5) as usize;
  let k = n as f64;
  let first = x - k * f64::from_bits(0x3fb9_21fb_5440_0000);
  let middle = k * f64::from_bits(0x3d90_b461_1a60_0000);
  let r = first - middle;
  let tail = ((first - r) - middle) - k * f64::from_bits(0x3b63_198a_2e03_7073);

  // Evaluate (sin(r) - r) / r³ and (cos(r) - 1) / r² together. The highest
  // term uses the first remainder, as in the two HotSpot intrinsics.
  let r2 = r * r;
  let r4 = r2 * r2;
  let sin_poly =
    (-1.0 / 6.0 + (1.0 / 120.0) * r2) + r4 * (-1.0 / 5040.0 + (1.0 / 362880.0) * first * r);
  let cos_poly = (-0.5 + (1.0 / 24.0) * r2) + r4 * (-1.0 / 720.0 + (1.0 / 40320.0) * first * r);

  // Reconstruct sin(t + r + tail). Recover both addition errors in the
  // linear term before adding the two polynomial corrections in order.
  let evaluate = |sin: Sample, cos: Sample, sign: f64| {
    let large = sign * cos.scale * r;
    let small = sign * cos.offset * r;
    let partial = sin.hi + large;
    let high = partial + small;
    let error1 = (sin.hi - partial) + large;
    let error2 = (partial - high) + small;
    let cosine = sign * (cos.scale + cos.offset);
    let correction = sin.lo + tail * (cosine - sin.hi * r);
    let low =
      correction + error1 + error2 + sin_poly * (cosine * r * r2) + cos_poly * (sin.hi * r2);
    high + low
  };

  // Reflect the table index at π/2. The cosine is a quarter turn ahead.
  let i = n.abs_diff(16);
  let sin = QUARTER[16 - i];
  let cos = QUARTER[i];
  let sign = if n > 16 { -1.0 } else { 1.0 };
  (
    evaluate(sin, cos, sign).copysign(angle),
    sign * evaluate(cos, sin, -sign),
  )
}

/// Uses the decimal and exponent conventions of Java's Float.toString and Double.toString.
pub(crate) fn format_java_float<T>(value: T) -> String
where
  T: Copy + Into<f64> + fmt::Debug + fmt::Display + fmt::UpperExp + FromStr + PartialEq,
{
  // Keep the original precision when formatting the significand.
  let number = value.into();
  if number.is_infinite() {
    return if number.is_sign_positive() {
      "Infinity".to_owned()
    } else {
      "-Infinity".to_owned()
    };
  }
  if number.is_nan() || number == 0.0 {
    return format!("{value:?}");
  }
  // At the shortest precision, prefer the nearest decimal with ties to even.
  let (shortest, nearest) = if (1e-3..1e7).contains(&number.abs()) {
    let decimal = format!("{value:?}");
    let precision = decimal
      .split_once('.')
      .map_or(1, |(_, fraction)| fraction.len());
    (decimal, format!("{value:.precision$}"))
  } else {
    // Scientific notation retains at least one digit after the decimal point.
    let scientific = format!("{value:E}");
    let precision = scientific
      .split_once('E')
      .and_then(|(significand, _)| significand.split_once('.'))
      .map_or(1, |(_, fraction)| fraction.len());
    (scientific, format!("{value:.precision$E}"))
  };

  // At a power of two the spacing can be asymmetric. Only consider a
  // different decimal if it rounds back to the original float.
  if nearest == shortest || nearest.parse::<T>().is_ok_and(|n| n == value) {
    nearest
  } else {
    shortest
  }
}

#[derive(Debug, Clone)]
pub enum Number {
  U8(u8),
  I16(i16),
  I32(i32),
  I64(i64),
  F32(f32),
  F64(f64),
  BigInt(BigInt),
}

impl Number {
  pub fn to_i8(&self) -> Option<u8> {
    match self {
      Number::U8(n) => Some(*n),
      Number::I16(n) => n.to_u8(),
      Number::I32(n) => n.to_u8(),
      Number::I64(n) => n.to_u8(),
      // Convert to i32 first, then narrow to the low eight bits.
      Number::F32(n) => Some(*n as i32 as u8),
      Number::F64(n) => Some(*n as i32 as u8),
      Number::BigInt(n) => n.to_u8(),
    }
  }

  pub fn to_i16(&self) -> Option<i16> {
    match self {
      Number::U8(n) => n.to_i16(),
      Number::I16(n) => Some(*n),
      Number::I32(n) => n.to_i16(),
      Number::I64(n) => n.to_i16(),
      // Convert to i32 first, then narrow to the low sixteen bits.
      Number::F32(n) => Some(*n as i32 as i16),
      Number::F64(n) => Some(*n as i32 as i16),
      Number::BigInt(n) => n.to_i16(),
    }
  }

  pub fn to_i32(&self) -> Option<i32> {
    match self {
      Number::U8(n) => n.to_i32(),
      Number::I16(n) => n.to_i32(),
      Number::I32(n) => Some(*n),
      Number::I64(n) => n.to_i32(),
      // The cast saturates overflow and converts NaN to zero.
      Number::F32(n) => Some(*n as i32),
      Number::F64(n) => Some(*n as i32),
      Number::BigInt(n) => n.to_i32(),
    }
  }

  pub fn to_i64(&self) -> Option<i64> {
    match self {
      Number::U8(n) => n.to_i64(),
      Number::I16(n) => n.to_i64(),
      Number::I32(n) => n.to_i64(),
      Number::I64(n) => Some(*n),
      Number::F32(n) => Some(*n as i64),
      Number::F64(n) => Some(*n as i64),
      Number::BigInt(n) => n.to_i64(),
    }
  }

  pub fn to_f32(&self) -> Option<f32> {
    match self {
      Number::U8(n) => n.to_f32(),
      Number::I16(n) => n.to_f32(),
      Number::I32(n) => n.to_f32(),
      Number::I64(n) => n.to_f32(),
      Number::F32(n) => Some(*n),
      Number::F64(n) => n.to_f32(),
      Number::BigInt(n) => n.to_f32(),
    }
  }

  pub fn to_f64(&self) -> Option<f64> {
    match self {
      Number::U8(n) => n.to_f64(),
      Number::I16(n) => n.to_f64(),
      Number::I32(n) => n.to_f64(),
      Number::I64(n) => n.to_f64(),
      Number::F32(n) => n.to_f64(),
      Number::F64(n) => Some(*n),
      Number::BigInt(n) => n.to_f64(),
    }
  }
}

impl PartialEq for Number {
  fn eq(&self, other: &Self) -> bool {
    match (self, other) {
      (Self::U8(a), Self::U8(b)) => a == b,
      (Self::I16(a), Self::I16(b)) => a == b,
      (Self::I32(a), Self::I32(b)) => a == b,
      (Self::I64(a), Self::I64(b)) => a == b,
      (Self::F32(a), Self::F32(b)) => CoreHelper::compare_f32(*a, *b).is_eq(),
      (Self::F64(a), Self::F64(b)) => CoreHelper::compare_f64(*a, *b).is_eq(),
      (Self::BigInt(a), Self::BigInt(b)) => a == b,
      _ => false,
    }
  }
}

impl fmt::Display for Number {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Number::U8(v) => write!(f, "{v}"),
      Number::I16(v) => write!(f, "{v}"),
      Number::I32(v) => write!(f, "{v}"),
      Number::I64(v) => write!(f, "{v}"),
      Number::F32(v) => write!(f, "{v}"),
      Number::F64(v) => write!(f, "{v}"),
      Number::BigInt(v) => write!(f, "{v}"),
    }
  }
}
impl Hash for Number {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    match self {
      Number::U8(v) => v.hash(state),
      Number::I16(v) => v.hash(state),
      Number::I32(v) => v.hash(state),
      Number::I64(v) => v.hash(state),
      Number::F32(v) => (BitUtil::float_to_int_bits(*v) as u32).hash(state),
      Number::F64(v) => (BitUtil::double_to_long_bits(*v) as u64).hash(state),
      Number::BigInt(v) => v.hash(state),
    }
  }
}
impl_from_for_enum!(
    Number,
    u8 => U8,
    i16 => I16,
    i32 => I32,
    i64 => I64,
    f32 => F32,
    f64 => F64,
    BigInt => BigInt,
);

/// Parses a trimmed decimal or hexadecimal literal at double precision, including the supported
/// type suffixes and signed special values.
pub(crate) fn parse_java_double(word: &str) -> Option<f64> {
  parse_floating_point(word, |hex| {
    Some(f64::from_bits(parse_hex::<52, 1023>(hex)?))
  })
}

/// Parses a trimmed floating-point literal directly at single precision to avoid rounding a
/// double-precision intermediate.
pub(crate) fn parse_java_float(word: &str) -> Option<f32> {
  parse_floating_point(word, |hex| {
    Some(f32::from_bits(parse_hex::<23, 127>(hex)? as u32))
  })
}

// Float.parseFloat and Double.parseDouble accept type suffixes and hexadecimal literals.
// Round directly to the requested precision, including halfway cases.
fn parse_floating_point<T, F>(word: &str, from_hex: F) -> Option<T>
where
  T: FromStr + From<f32> + std::ops::Neg<Output = T>,
  F: FnOnce(&str) -> Option<T>,
{
  match word {
    "NaN" | "+NaN" | "-NaN" => return Some(f32::NAN.into()),
    "Infinity" | "+Infinity" => return Some(f32::INFINITY.into()),
    "-Infinity" => return Some(f32::NEG_INFINITY.into()),
    _ => {},
  }
  let value = word.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(word);
  let unsigned = value.strip_prefix(['-', '+']).unwrap_or(value);
  if let Some(hex) = unsigned
    .strip_prefix("0x")
    .or_else(|| unsigned.strip_prefix("0X"))
  {
    let number = from_hex(hex)?;
    return Some(if value.starts_with('-') {
      -number
    } else {
      number
    });
  }
  if !unsigned.starts_with(|ch: char| ch.is_ascii_digit() || ch == '.') {
    return None;
  }
  let number = value.parse().ok()?;
  // Rust stops accumulating exponent digits at 0x10000. A long significand
  // can cancel that exponent, even down to the subnormal range (1e-324).
  // Combine the decimal point and exponent before rounding in that case.
  if value.len() >= 0x10000 - 324
    && let Some((significand, exponent)) = unsigned.split_once(['e', 'E'])
  {
    let scale = parse_exponent(exponent)?;
    let point = significand.find('.').unwrap_or(significand.len());
    let digits = significand.replace('.', "");
    let significant = digits.trim_start_matches('0');
    if !significant.is_empty() {
      let leading_zeros = digits.len() - significant.len();
      let scale = scale.saturating_add(point as i64 - leading_zeros as i64);
      let sign = if value.starts_with('-') { "-" } else { "" };
      let significant = significant.trim_end_matches('0');
      return format!("{sign}0.{significant}e{scale}").parse().ok();
    }
  }
  Some(number)
}

fn parse_exponent(exponent: &str) -> Option<i64> {
  let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
  if digits.is_empty() || !digits.bytes().all(|ch| ch.is_ascii_digit()) {
    return None;
  }
  Some(exponent.parse::<i64>().unwrap_or_else(|_| {
    if exponent.starts_with('-') {
      i64::MIN
    } else {
      i64::MAX
    }
  }))
}

fn parse_hex<const FRACTION_BITS: i64, const BIAS: i64>(hex: &str) -> Option<u64> {
  let (significand, exponent) = hex.split_once(['p', 'P'])?;
  let mut scale = parse_exponent(exponent)?;
  let mut bits = 0u64;
  let mut has_digit = false;
  let mut fraction = false;
  let mut sticky = false;
  for ch in significand.chars() {
    if ch == '.' && !fraction {
      fraction = true;
      continue;
    }
    let digit = u64::from(ch.to_digit(16)?);
    has_digit = true;
    if fraction {
      scale = scale.saturating_sub(4);
    }
    // Retain enough significant bits for either precision plus guard bits. Record any nonzero
    // discarded digits in `sticky` to distinguish an exact tie from a value just above it.
    if bits < 1 << 56 {
      bits = (bits << 4) | digit;
    } else {
      sticky |= digit != 0;
      scale = scale.saturating_add(4);
    }
  }
  if !has_digit {
    return None;
  }
  if bits == 0 {
    return Some(0);
  }
  let top_bit = 63 - i64::from(bits.leading_zeros());
  let exponent = scale.saturating_add(top_bit);
  if exponent > BIAS {
    return Some(((2 * BIAS + 1) as u64) << FRACTION_BITS);
  }
  let min_normal = 1 - BIAS;
  let min_subnormal = min_normal - FRACTION_BITS;
  // Below half the smallest subnormal, rounding always gives zero. Keep the boundary exponent for
  // the tie test below.
  if exponent < min_subnormal - 1 {
    return Some(0);
  }

  // Round once to nearest, ties to even, including subnormals.
  let shift = (top_bit - FRACTION_BITS).max(min_subnormal - scale);
  let mantissa = if shift > 0 {
    let half = 1u64 << (shift - 1);
    let tail = bits & ((1u64 << shift) - 1);
    let kept = bits >> shift;
    kept + u64::from(tail > half || (tail == half && (sticky || kept & 1 != 0)))
  } else {
    bits << -shift
  };
  // The leading bit of a normal significand supplies one unit of the biased exponent.
  let base = ((exponent.max(min_normal) - min_normal) as u64) << FRACTION_BITS;
  Some(base + mantissa)
}
