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
use crate::spatial3d::geom::serializable_object::{
  read_object_with_planet_model, read_planet_object, write_object, write_planet_object,
};
use crate::spatial3d::geom::standard_objects::{GeoAreaShapeEnum, PlanetObjectEnum, SpatialObject};
use crate::test::spatial3d::random_geo_3d_shape_generator::{
  random_geo_point, random_geo_shape, random_planet_model, random_shape_type,
};
use crate::test_framework::core::util::lucene_test_case::random;

/// Tests the binary representation of spatial values.
#[allow(dead_code)] // for quick search
struct TestRandomBinaryCodec;

/// Write a point with its type tag, then recover it using the same planet model.
#[test]
fn test_random_point_codec() -> Result<()> {
  let mut random = random();
  for _ in 0..10 {
    let planet_model = random_planet_model(&mut random)?;
    let shape = random_geo_point(&mut random, &planet_model)?;
    let mut output_stream = Vec::new();
    write_object(&mut output_stream, &shape)?;
    let mut input_stream = output_stream.as_slice();
    let shape_copy = read_object_with_planet_model(planet_model, &mut input_stream)?;
    let msg = shape.to_string();
    let SpatialObject::GeoPoint(shape_copy) = shape_copy else {
      panic!("{msg}");
    };
    assert_eq!(shape, shape_copy, "{msg}");
  }
  Ok(())
}

/// Round-trip a shape with its planet model.
#[test]
fn test_random_planet_object_codec() -> Result<()> {
  let mut random = random();
  for _ in 0..100 {
    let planet_model = random_planet_model(&mut random)?;
    let shape_type = random_shape_type(&mut random);
    let shape = random_geo_shape(&mut random, shape_type, &planet_model)?;
    let mut output_stream = Vec::new();
    write_planet_object(&mut output_stream, &shape)?;
    let mut input_stream = output_stream.as_slice();
    let shape_copy = read_planet_object(&mut input_stream)?;
    let msg = shape.to_string();
    assert_eq!(PlanetObjectEnum::from(shape), shape_copy, "{msg}");
  }
  Ok(())
}

/// Round-trip a shape using the supplied planet model.
#[test]
fn test_random_shape_codec() -> Result<()> {
  let mut random = random();
  for _ in 0..100 {
    let planet_model = random_planet_model(&mut random)?;
    let shape_type = random_shape_type(&mut random);
    let shape = random_geo_shape(&mut random, shape_type, &planet_model)?;
    let mut output_stream = Vec::new();
    write_object(&mut output_stream, &shape)?;
    let mut input_stream = output_stream.as_slice();
    let shape_copy = read_object_with_planet_model(planet_model, &mut input_stream)?;
    let msg = shape.to_string();
    assert_eq!(shape, GeoAreaShapeEnum::try_from(shape_copy)?, "{msg}");
  }
  Ok(())
}
