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
/// Internal vector arithmetic and sorted-buffer search. The vectorization provider
/// selects a concrete implementation for static dispatch.
pub trait VectorUtilSupport {
  /// Calculates the dot product of two `f32` slices.
  fn dot_product_f32(&self, a: &[f32], b: &[f32]) -> f32;

  /// Returns the cosine similarity between the two vectors.
  fn cosine_f32(&self, v1: &[f32], v2: &[f32]) -> f32;

  /// Returns the sum of squared differences of the two vectors.
  fn square_distance_f32(&self, a: &[f32], b: &[f32]) -> f32;

  /// Returns the dot product computed over signed bytes.
  fn dot_product_u8(&self, a: &[u8], b: &[u8]) -> i32;

  /// Computes the dot product of unsigned four-bit components. At most one input can be
  /// packed. Its high nibbles correspond to the first half of the other input and its
  /// low nibbles to the second half.
  fn int4_dot_product(&self, a: &[u8], apacked: bool, b: &[u8], bpacked: bool) -> i32;

  /// Computes cosine similarity treating both byte slices as signed components.
  fn cosine_u8(&self, a: &[u8], b: &[u8]) -> f32;

  /// Sums squared differences of the signed byte components.
  fn square_distance_u8(&self, a: &[u8], b: &[u8]) -> i32;

  /// Finds the first index in `from..to` whose value is at least `target`, or returns `to`
  /// if none qualifies. The searched range must be sorted in nondecreasing order.
  fn find_next_geq(&self, buffer: &[i32], target: i32, from: usize, to: usize) -> usize;
}
