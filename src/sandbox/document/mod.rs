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
//! Point fields include [`BigIntegerPoint`](big_integer_point::BigIntegerPoint) for 128-bit
//! integers and [`HalfFloatPoint`](half_float_point::HalfFloatPoint) for half-precision numbers.
//! For geospatial points specified by latitude and longitude, see the core
//! [`LatLonPoint`](crate::core::document::lat_lon_point::LatLonPoint) field.

pub mod big_integer_point;
pub mod float_point_nearest_neighbor;
pub mod half_float_point;
pub mod lat_lon_bounding_box;
