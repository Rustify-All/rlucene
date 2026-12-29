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
use crate::spatial3d::geom::planet_model::PlanetModel;
use std::sync::Arc;

/// The state shared by shapes defined on a particular planet.
///
/// Shapes borrow the model through [`Self::get_planet_model`] and supply
/// their own serialization. Equality and hashing here depend only on the model.
///
/// This is an internal implementation detail of Geo3D.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct BasePlanetObject {
  /// The surface on which the shape's geometry is defined.
  pub planet_model: Arc<PlanetModel>,
}

impl BasePlanetObject {
  /// Retains the supplied model for all operations on the shape.
  pub fn new(planet_model: Arc<PlanetModel>) -> Self {
    Self { planet_model }
  }

  /// Borrows the model supplied at construction.
  pub fn get_planet_model(&self) -> &Arc<PlanetModel> {
    &self.planet_model
  }

  /// Returns the planet model's hash code as the base of the shape's hash.
  pub fn hash_code(&self) -> i32 {
    self.planet_model.hash_code()
  }
}
