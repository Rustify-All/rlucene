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
use crate::spatial3d::geom::serializable_object::SerializableObject;
pub use crate::spatial3d::geom::standard_objects::PlanetObjectEnum;
use std::sync::Arc;

/// Associates a 3D shape or solid with a particular planet model.
///
/// The model determines the surface on which the shape's points lie and
/// supplies the coordinate limits used when encoding them.
///
/// This API is experimental.
pub trait PlanetObject: SerializableObject {
  /// Borrows the shared model provided when the shape was created.
  fn get_planet_model(&self) -> &Arc<PlanetModel>;
}
