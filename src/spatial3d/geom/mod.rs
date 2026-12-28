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
//! A planet model scales directions onto its surface. Positions use Earth-centered
//! Cartesian coordinates, with the positive Z axis through the north pole.
//! Latitude, longitude and angular distances are in radians.

pub mod geo_point;
pub mod membership;
pub mod planet_model;
pub mod planet_object;
pub mod serializable_object;
pub mod tools;
pub mod vector;
