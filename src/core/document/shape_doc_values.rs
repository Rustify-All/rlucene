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
use crate::core::document::lat_lon_shape_doc_values::{LatLonEncoder, LatLonShapeDocValues};
use crate::core::document::shape_field::{DecodedTriangle, DecodedTriangleType, QueryRelation};
use crate::core::document::spatial_query::EncodedRectangle;
use crate::core::document::xy_shape_doc_values::{XYEncoder, XYShapeDocValues};
use crate::core::geo::component2d::Component2D;
use crate::core::index::BytesRef;
use crate::core::index::point_values::Relation;
use crate::core::search::query::Query;
use crate::core::store::byte_array_data_input::ByteArrayDataInput;
use crate::core::store::byte_buffers_data_output::ByteBuffersDataOutput;
use crate::core::store::data_input::DataInput;
use crate::core::store::data_input_ext::DataInputExt;
use crate::core::store::data_output::DataOutput;
use crate::core::util::access::ByteSource;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::group_vint_util::GroupVIntUtil;
use crate::core::util::number::java_hypot;
use crate::core::util::{Comparator, ToInt, TryIntoInt};
use std::borrow::Cow;
use std::fmt::{self, Display, Formatter};
use std::marker::PhantomData;

/// Binary doc values for geographic and Cartesian shapes.
///
/// The two encodings are implemented by
/// [`LatLonShapeDocValues`](crate::core::document::lat_lon_shape_doc_values::LatLonShapeDocValues)
/// and [`XYShapeDocValues`](crate::core::document::xy_shape_doc_values::XYShapeDocValues).
///
/// Each binary value represents one tessellation. Combining independently
/// encoded geometries would require their original weights, such as polygon
/// areas, to recompute the centroid. Those weights are not serialized.
pub struct ShapeDocValues<E: Encoder, B: ByteSource = Vec<u8>> {
  // The comparator's reader owns the BytesRef so it can also borrow a document's bytes
  // without a self-referential field or a second copy of the binary value.
  shape_comparator: ShapeComparator<E, B>,
}

/// First byte of the serialized tree. The reader checks it in debug builds.
const VERSION: u8 = 0;

impl<E: Encoder> ShapeDocValues<E> {
  /// Creates a shape doc value from a tessellation.
  pub(crate) fn from_tessellation<D>(tessellation: Vec<DecodedTriangle>) -> Result<D>
  where
    D: ShapeDocValuesBase<Vec<u8>, Encoder = E>,
  {
    let data = Self::compute_binary_value(tessellation)?;
    Self::from_binary_value(data)
  }

  /// Transfers the binary value to the field while retaining the decoded metadata.
  pub(crate) fn take_binary_value(&mut self) -> BytesRef<Vec<u8>> {
    let data = &mut self.shape_comparator.dv_reader.data;
    data.reset_meta(0, 0);
    std::mem::take(&mut data.bytes.0)
  }
}

impl<E: Encoder, B: ByteSource> ShapeDocValues<E, B> {
  /// Creates a shape doc value from a serialized value.
  pub(crate) fn from_binary_value<D>(binary_value: BytesRef<B>) -> Result<D>
  where
    D: ShapeDocValuesBase<B, Encoder = E>,
  {
    let shape_comparator = ShapeComparator::<E, B>::new(binary_value).map_err(|error| {
      if error.is_io_error() {
        LuceneError::illegal_argument(format!(
          "unable to read binary shape doc value field. {error}"
        ))
      } else {
        error
      }
    })?;
    let base = Self { shape_comparator };
    let centroid = D::compute_centroid(&base)?;
    let bounding_box = D::compute_bounding_box(&base)?;
    Ok(D::from_parts(base, centroid, bounding_box))
  }

  /// Returns the encoded doc values field.
  #[allow(dead_code)]
  pub(crate) fn binary_value(&self) -> &BytesRef<B> {
    &self.shape_comparator.dv_reader.data.bytes.0
  }

  /// Returns the number of tree entries, including point and line components.
  pub fn number_of_terms(&self) -> i32 {
    self.shape_comparator.number_of_terms()
  }

  /// Returns the minimum encoded x of the reader's current box. This
  /// starts as the root box and can change during traversal.
  pub fn get_encoded_min_x(&self) -> i32 {
    self.shape_comparator.get_min_x()
  }

  /// Returns the minimum encoded y of the reader's current box. This
  /// starts as the root box and can change during traversal.
  pub fn get_encoded_min_y(&self) -> i32 {
    self.shape_comparator.get_min_y()
  }

  /// Returns the maximum encoded x of the reader's current box. This
  /// starts as the root box and can change during traversal.
  pub fn get_encoded_max_x(&self) -> i32 {
    self.shape_comparator.get_max_x()
  }

  /// Returns the maximum encoded y of the reader's current box. This
  /// starts as the root box and can change during traversal.
  pub fn get_encoded_max_y(&self) -> i32 {
    self.shape_comparator.get_max_y()
  }

  /// Retrieves the encoded x coordinate of the centroid.
  pub(crate) fn get_encoded_centroid_x(&self) -> i32 {
    self.shape_comparator.get_centroid_x()
  }

  /// Retrieves the encoded y coordinate of the centroid.
  pub(crate) fn get_encoded_centroid_y(&self) -> i32 {
    self.shape_comparator.get_centroid_y()
  }

  /// Returns the highest dimension (point, line, or triangle) used to compute the centroid.
  pub fn get_highest_dimension(&self) -> DecodedTriangleType {
    self.shape_comparator.get_highest_dimension()
  }
}

impl<E: Encoder> ShapeDocValues<E> {
  fn compute_binary_value(tessellation: Vec<DecodedTriangle>) -> Result<BytesRef<Vec<u8>>> {
    // Store each node before its left and right subtrees so the writer can stream them in order.
    let mut dfs_serialized = Vec::with_capacity(tessellation.len());
    let writer = Self::build_tree(tessellation, &mut dfs_serialized)
      .and_then(|_| Writer::new::<E>(&dfs_serialized))
      .map_err(|error| {
        if error.is_io_error() {
          LuceneError::unchecked_io_error(format!(
            "Internal error building LatLonShapeDocValues. Got {error}"
          ))
        } else {
          error
        }
      })?;
    Ok(writer.get_bytes_ref())
  }

  /// General geometry queries over shape doc values are not yet implemented.
  pub fn new_geometry_query<I>(
    _field: &str,
    _relation: QueryRelation,
    _geometries: I,
  ) -> Option<Query>
  where
    I: IntoIterator,
  {
    // TODO: Build a geometry query over the serialized shape once that query is supported.
    None
  }
}

impl<E: Encoder, B: ByteSource> ShapeDocValues<E, B> {
  /// Relates the shape to a two-dimensional query component.
  pub fn relate<C: Component2D>(&mut self, component: &C) -> Result<Relation> {
    self.shape_comparator.relate(component)
  }
}

/// Converts coordinates between the geometry and its binary representation.
pub trait Encoder: Clone + Copy + Send + Sync + 'static {
  fn encode_x(x: f64) -> Result<i32>;
  fn encode_y(y: f64) -> Result<i32>;
  fn decode_x(encoded: i32) -> f64;
  fn decode_y(encoded: i32) -> f64;
}

/// Geometry-specific operations for owned fields and borrowed query values.
pub trait ShapeDocValuesBase<B: ByteSource>: Sized {
  type Encoder: Encoder;
  type Centroid;
  type BoundingBox;

  // The geometry is computed from the initialized tree before the concrete value exists.
  fn from_parts(
    base: ShapeDocValues<Self::Encoder, B>,
    centroid: Self::Centroid,
    bounding_box: Self::BoundingBox,
  ) -> Self;

  fn base(&self) -> &ShapeDocValues<Self::Encoder, B>;
  fn base_mut(&mut self) -> &mut ShapeDocValues<Self::Encoder, B>;

  fn compute_centroid(base: &ShapeDocValues<Self::Encoder, B>) -> Result<Self::Centroid>;
  fn compute_bounding_box(base: &ShapeDocValues<Self::Encoder, B>) -> Result<Self::BoundingBox>;
  fn get_centroid(&self) -> &Self::Centroid;
  fn get_bounding_box(&self) -> &Self::BoundingBox;
}

// Delegate to the shared shape data without exposing the tree through Deref.
macro_rules! impl_shape_doc_values {
  ($shape:ident, $encoder:ty) => {
    impl<B: ByteSource> $shape<B> {
      /// Returns the number of terms in the tessellation.
      pub fn number_of_terms(&self) -> i32 {
        self.base.number_of_terms()
      }

      /// Returns the minimum encoded x of the reader's current box. This
      /// starts as the root box and can change during traversal.
      pub fn get_encoded_min_x(&self) -> i32 {
        self.base.get_encoded_min_x()
      }

      /// Returns the minimum encoded y of the reader's current box. This
      /// starts as the root box and can change during traversal.
      pub fn get_encoded_min_y(&self) -> i32 {
        self.base.get_encoded_min_y()
      }

      /// Returns the maximum encoded x of the reader's current box. This
      /// starts as the root box and can change during traversal.
      pub fn get_encoded_max_x(&self) -> i32 {
        self.base.get_encoded_max_x()
      }

      /// Returns the maximum encoded y of the reader's current box. This
      /// starts as the root box and can change during traversal.
      pub fn get_encoded_max_y(&self) -> i32 {
        self.base.get_encoded_max_y()
      }

      /// Returns the highest dimension used to compute the centroid.
      pub fn get_highest_dimension(&self) -> DecodedTriangleType {
        self.base.get_highest_dimension()
      }

      /// Relates this shape to a query component.
      pub fn relate<C: Component2D>(&mut self, component: &C) -> Result<Relation> {
        self.base.relate(component)
      }
    }

    impl $shape {
      /// General geometry queries over shape doc values are not yet implemented.
      pub fn new_geometry_query<I: IntoIterator>(
        field: &str,
        relation: QueryRelation,
        geometries: I,
      ) -> Option<Query> {
        ShapeDocValues::<$encoder>::new_geometry_query(field, relation, geometries)
      }
    }
  };
}

impl_shape_doc_values!(LatLonShapeDocValues, LatLonEncoder);
impl_shape_doc_values!(XYShapeDocValues, XYEncoder);

impl<E: Encoder> ShapeDocValues<E> {
  /// Builds the tessellation tree in depth-first order and returns the
  /// root index. An empty tessellation is rejected. A single component
  /// needs no partitioning but still needs its weighted centroid normalized
  /// when the weight is nonzero.
  fn build_tree(
    tessellation: Vec<DecodedTriangle>,
    dfs_serialized: &mut Vec<TreeNode>,
  ) -> Result<usize> {
    if tessellation.len() == 1 {
      let mut node = TreeNode::new::<E>(
        tessellation
          .into_iter()
          .next()
          .ok_or_else(|| LuceneError::illegal_argument("empty tessellation"))?,
      );
      #[allow(clippy::collapsible_if, reason = "Keep the Java branch order explicit")]
      if node.triangle.type_ == DecodedTriangleType::Line {
        if node.length != 0.0 {
          node.mid_x /= node.length;
          node.mid_y /= node.length;
        }
      } else if node.triangle.type_ == DecodedTriangleType::Triangle {
        if node.signed_area != 0.0 {
          node.mid_x /= node.signed_area;
          node.mid_y /= node.signed_area;
        }
      }
      node.highest_type = node.triangle.type_;
      dfs_serialized.push(node);
      return Ok(0);
    }
    let mut triangles = Vec::with_capacity(tessellation.len());
    let mut min_y = i32::MAX;
    let mut min_x = i32::MAX;
    let mut max_y = i32::MIN;
    let mut max_x = i32::MIN;

    // Running stats for computing the centroid.
    let mut total_signed_area = 0.0;
    let mut total_length = 0.0;
    let mut num_x_pnt = 0.0;
    let mut num_y_pnt = 0.0;
    let mut num_x_lin = 0.0;
    let mut num_y_lin = 0.0;
    let mut num_x_ply = 0.0;
    let mut num_y_ply = 0.0;
    let mut highest_type = DecodedTriangleType::Point;

    for t in tessellation {
      let node = triangles.push_mut(TreeNode::new::<E>(t));
      // Compute the bbox values up front.
      min_y = min_y.min(node.min_y);
      min_x = min_x.min(node.min_x);
      max_y = max_y.max(node.max_y);
      max_x = max_x.max(node.max_x);

      // Compute the running centroid stats.
      total_signed_area += node.signed_area; // Only nondegenerate triangles contribute area.
      total_length += node.length; // Only nonzero segments contribute length.
      if node.triangle.type_ == DecodedTriangleType::Point {
        num_x_pnt += node.mid_x;
        num_y_pnt += node.mid_y;
      } else if node.triangle.type_ == DecodedTriangleType::Line {
        if highest_type == DecodedTriangleType::Point {
          highest_type = DecodedTriangleType::Line;
        }
        num_x_lin += node.mid_x;
        num_y_lin += node.mid_y;
      } else {
        if highest_type != DecodedTriangleType::Triangle {
          highest_type = DecodedTriangleType::Triangle;
        }
        num_x_ply += node.mid_x;
        num_y_ply += node.mid_y;
      }
    }
    let count: i32 = triangles.len().try_convert()?;
    let root_id = Self::create_tree(&mut triangles, 0, count - 1, false, None, dfs_serialized)?
      .ok_or_else(|| LuceneError::illegal_state("empty tessellation"))?;
    let root = &mut dfs_serialized[root_id];

    // Pull up min values for the root node so the bbox is consistent.
    root.min_y = min_y;
    root.min_x = min_x;

    // Set the highest dimensional type.
    root.highest_type = highest_type;

    // Use only components of the highest dimension present. Average point
    // coordinates directly. For lines and triangles normalize the weighted
    // sum only if the corresponding total weight is nonzero.
    if highest_type == DecodedTriangleType::Point {
      root.mid_x = num_x_pnt / f64::from(count);
      root.mid_y = num_y_pnt / f64::from(count);
    } else if highest_type == DecodedTriangleType::Line {
      // The numerator is the sum of segment midpoints weighted by segment length.
      // Divide by total length per
      // https://www.ae.msstate.edu/vlsm/shape/centroid_of_a_line/straight.htm
      root.mid_x = num_x_lin;
      root.mid_y = num_y_lin;
      if total_length != 0.0 {
        root.mid_x /= total_length;
        root.mid_y /= total_length;
      }
    } else {
      // Weight each triangle centroid by its absolute area and divide by
      // the sum of those areas. See http://www.faqs.org/faqs/graphics/algorithms-faq/
      root.mid_x = num_x_ply;
      root.mid_y = num_y_ply;
      if total_signed_area != 0.0 {
        root.mid_x /= total_signed_area;
        root.mid_y /= total_signed_area;
      }
    }
    Ok(root_id)
  }

  /// Creates the tree. Links are indices in DFS order so a node and its parent
  /// can both be updated without self-referential borrows.
  fn create_tree(
    triangles: &mut [TreeNode],
    low: i32,
    high: i32,
    split_x: bool,
    parent: Option<usize>,
    dfs_serialized: &mut Vec<TreeNode>,
  ) -> Result<Option<usize>> {
    if low > high {
      return Ok(None);
    }
    // Select the median by minimum coordinate, breaking ties by the maximum
    // on the same axis. Start with y and alternate axes on descent.
    let mid = ((low as u32 + high as u32) >> 1) as i32;
    if low < high {
      let comparator = TreeNodeComparator { split_x };
      ArrayUtil::select(
        triangles,
        low as usize,
        high as usize + 1,
        mid as usize,
        &comparator,
      )?;
    }
    let new_node = dfs_serialized.len();
    dfs_serialized.push(std::mem::take(&mut triangles[mid as usize]));
    // Keep the parent index so the writer can retrieve its coordinate maxima.
    dfs_serialized[new_node].parent = parent;

    // Add children.
    let left = Self::create_tree(
      triangles,
      low,
      mid - 1,
      !split_x,
      Some(new_node),
      dfs_serialized,
    )?;
    dfs_serialized[new_node].left = left;
    let right = Self::create_tree(
      triangles,
      mid + 1,
      high,
      !split_x,
      Some(new_node),
      dfs_serialized,
    )?;
    dfs_serialized[new_node].right = right;
    let (prefix, children) = dfs_serialized.split_at_mut(new_node + 1);
    let node = &mut prefix[new_node];
    // Extend this component’s bounds to cover both subtrees before sizing their deltas.
    if let Some(id) = left {
      let child = &children[id - new_node - 1];
      node.min_x = node.min_x.min(child.min_x);
      node.min_y = node.min_y.min(child.min_y);
      node.max_x = node.max_x.max(child.max_x);
      node.max_y = node.max_y.max(child.max_y);
    }
    if let Some(id) = right {
      let child = &children[id - new_node - 1];
      node.min_x = node.min_x.min(child.min_x);
      node.min_y = node.min_y.min(child.min_y);
      node.max_x = node.max_x.max(child.max_x);
      node.max_y = node.max_y.max(child.max_y);
    }

    // Only now are the parent maxima final. A child's size includes its
    // bounds, header, vertices and descendants. Its own length prefix
    // is accounted for by the parent.
    if let Some(id) = left {
      let child = &mut children[id - new_node - 1];
      // Bounding box size.
      child.byte_size += vlong_size(node.max_x as i64 - child.min_x as i64);
      child.byte_size += vlong_size(node.max_y as i64 - child.min_y as i64);
      child.byte_size += vlong_size(node.max_x as i64 - child.max_x as i64);
      child.byte_size += vlong_size(node.max_y as i64 - child.max_y as i64);
      // Component size.
      child.byte_size += Self::compute_component_size(child, node.max_x, node.max_y);
      // Count the length prefix as well as the bytes it lets the reader skip.
      node.byte_size += vint_size(child.byte_size) + child.byte_size;
    }
    if let Some(id) = right {
      let child = &mut children[id - new_node - 1];
      // Bounding box size.
      child.byte_size += vlong_size(node.max_x as i64 - child.min_x as i64);
      child.byte_size += vlong_size(node.max_y as i64 - child.min_y as i64);
      child.byte_size += vlong_size(node.max_x as i64 - child.max_x as i64);
      child.byte_size += vlong_size(node.max_y as i64 - child.max_y as i64);
      // Component size.
      child.byte_size += Self::compute_component_size(child, node.max_x, node.max_y);
      // Count the length prefix as well as the bytes it lets the reader skip.
      node.byte_size += vint_size(child.byte_size) + child.byte_size;
    }
    Ok(Some(new_node))
  }

  fn compute_component_size(node: &TreeNode, max_x: i32, max_y: i32) -> i32 {
    let mut size = 0;
    let t = &node.triangle;
    size += vlong_size(max_x as i64 - t.a_x as i64);
    size += vlong_size(max_y as i64 - t.a_y as i64);
    if t.type_ == DecodedTriangleType::Line || t.type_ == DecodedTriangleType::Triangle {
      size += vlong_size(max_x as i64 - t.b_x as i64);
      size += vlong_size(max_y as i64 - t.b_y as i64);
    }
    if t.type_ == DecodedTriangleType::Triangle {
      size += vlong_size(max_x as i64 - t.c_x as i64);
      size += vlong_size(max_y as i64 - t.c_y as i64);
    }
    size
  }
}

struct TreeNodeComparator {
  split_x: bool,
}

impl Comparator<TreeNode> for TreeNodeComparator {
  const TYPE: &'static str = "TreeNodeComparator";

  fn compare(&self, left: &TreeNode, right: &TreeNode) -> Result<i32> {
    let order = if self.split_x {
      left
        .min_x
        .cmp(&right.min_x)
        .then_with(|| left.max_x.cmp(&right.max_x))
    } else {
      left
        .min_y
        .cmp(&right.min_y)
        .then_with(|| left.max_y.cmp(&right.max_y))
    };
    Ok(order.to_int())
  }
}

/// In-memory binary tree of tessellated triangles. The tree follows ComponentTree,
/// originally derived from EdgeTree, and is serialized with variable-length integers.
#[derive(Default)]
struct TreeNode {
  /// Triangle stored at this tree node.
  triangle: DecodedTriangle,
  // Centroid running stats for this tree node.
  mid_x: f64,
  mid_y: f64,
  // Absolute planar area in decoded coordinates, used only to weight
  // triangle centroids. It is zero for collinear vertices and is not a
  // geodesic area.
  signed_area: f64,
  // Euclidean length of the decoded segment, used only to weight its
  // midpoint. Geographic coordinates here are degrees, not meters.
  length: f64,
  // Highest dimension represented by the shape when this node is the root.
  highest_type: DecodedTriangleType,
  // Bounding box of this node and all its descendants.
  min_x: i32,
  max_x: i32,
  min_y: i32,
  max_y: i32,
  // Indices of the left and right subtrees.
  left: Option<usize>,
  right: Option<usize>,
  parent: Option<usize>,
  byte_size: i32,
}

impl TreeNode {
  fn new<E: Encoder>(t: DecodedTriangle) -> Self {
    let min_x = t.a_x.min(t.b_x).min(t.c_x);
    let min_y = t.a_y.min(t.b_y).min(t.c_y);
    let max_x = t.a_x.max(t.b_x).max(t.c_x);
    let max_y = t.a_y.max(t.b_y).max(t.c_y);

    // Decode the coordinates before computing the component's contribution to the centroid.
    let ax = E::decode_x(t.a_x);
    let ay = E::decode_y(t.a_y);
    let (mid_x, mid_y, signed_area, length);
    if t.type_ == DecodedTriangleType::Point {
      mid_x = ax;
      mid_y = ay;
      signed_area = 0.0;
      length = 0.0;
    } else {
      let bx = E::decode_x(t.b_x);
      let by = E::decode_y(t.b_y);
      if t.type_ == DecodedTriangleType::Line {
        length = java_hypot(ax - bx, ay - by);
        mid_x = (0.5 * (ax + bx)) * length; // Weight both midpoint coordinates by length.
        mid_y = (0.5 * (ay + by)) * length;
        signed_area = 0.0;
      } else {
        let cx = E::decode_x(t.c_x);
        let cy = E::decode_y(t.c_y);
        signed_area = (0.5 * ((bx - ax) * (cy - ay) - (cx - ax) * (by - ay))).abs();
        mid_x = ((ax + bx + cx) / 3.0) * signed_area; // Weight both coordinates by absolute area.
        mid_y = ((ay + by + cy) / 3.0) * signed_area;
        length = 0.0;
      }
    }
    Self {
      triangle: t,
      mid_x,
      mid_y,
      signed_area,
      length,
      min_x,
      min_y,
      max_x,
      max_y,
      byte_size: 1, // header size is one byte, the rest is accumulated during construction
      ..Self::default()
    }
  }
}

/// Writes shape doc values to a data output array.
struct Writer {
  output: ByteBuffersDataOutput,
  bytes_ref: BytesRef<Vec<u8>>,
}

impl Writer {
  fn new<E: Encoder>(dfs_serialized: &[TreeNode]) -> Result<Self> {
    let mut writer = Self {
      output: ByteBuffersDataOutput::new(),
      bytes_ref: BytesRef::default(),
    };
    writer.write_tree::<E>(dfs_serialized)?;
    let bytes = writer.output.get_array_copy();
    let size: i32 = writer.output.size().try_convert()?;
    writer.bytes_ref = BytesRef::from_slice(bytes, 0, size as usize);
    Ok(writer)
  }

  fn get_bytes_ref(self) -> BytesRef<Vec<u8>> {
    self.bytes_ref
  }

  fn write_tree<E: Encoder>(&mut self, dfs_serialized: &[TreeNode]) -> Result<()> {
    // Write encoding version.
    self.output.write_byte(VERSION)?;
    // Count all components, including points and line segments.
    self
      .output
      .write_vint(dfs_serialized.len().try_convert()?)?;
    // Write root.
    let (root, nodes) = dfs_serialized
      .split_first()
      .ok_or_else(|| LuceneError::illegal_argument("empty tessellation"))?;
    // Shift each root bound by i32::MIN to write nonnegative VLongs.
    // Root order is min_x, max_x, min_y, max_y. Child order differs.
    self
      .output
      .write_vlong(root.min_x as i64 - i32::MIN as i64)?;
    self
      .output
      .write_vlong(root.max_x as i64 - i32::MIN as i64)?;
    self
      .output
      .write_vlong(root.min_y as i64 - i32::MIN as i64)?;
    self
      .output
      .write_vlong(root.max_y as i64 - i32::MIN as i64)?;

    // Apply the same translation to the two encoded centroid coordinates.
    self
      .output
      .write_vlong(E::encode_x(root.mid_x)? as i64 - i32::MIN as i64)?;
    self
      .output
      .write_vlong(E::encode_y(root.mid_y)? as i64 - i32::MIN as i64)?;
    // Write highest dimensional type.
    self.output.write_vint(root.highest_type as i32)?;
    // Write header.
    self.write_header(root)?;
    // Write component.
    self.write_component(root, root.max_x, root.max_y)?;

    for node in nodes {
      // Write each node.
      let parent = expect_invariant!(node.parent, "each non-root node has a parent in DFS order");
      self.write_node(node, &dfs_serialized[parent])?;
    }
    Ok(())
  }

  /// Writes a non-root node. The length prefix covers the remaining bytes
  /// of the entire subtree, whose descendants follow in depth-first order.
  fn write_node(&mut self, node: &TreeNode, parent: &TreeNode) -> Result<()> {
    // Write subtree total size.
    self.output.write_vint(node.byte_size)?; // variable
    // Write the four bounds as variable-length deltas from the parent's maxima.
    self.write_bounds(node, parent)?; // variable
    self.write_header(node)?; // 1 byte
    self.write_component(node, parent.max_x, parent.max_y) // variable
  }

  /// Writes x and y deltas for one vertex of a point, two of a segment or
  /// three of a triangle. Deltas are subtracted from the parent maxima on
  /// read. The root uses its own maxima.
  fn write_component(&mut self, node: &TreeNode, p_max_x: i32, p_max_y: i32) -> Result<()> {
    let t = &node.triangle;
    self.output.write_vlong(p_max_x as i64 - t.a_x as i64)?;
    self.output.write_vlong(p_max_y as i64 - t.a_y as i64)?;
    if t.type_ == DecodedTriangleType::Line || t.type_ == DecodedTriangleType::Triangle {
      self.output.write_vlong(p_max_x as i64 - t.b_x as i64)?;
      self.output.write_vlong(p_max_y as i64 - t.b_y as i64)?;
    }
    if t.type_ == DecodedTriangleType::Triangle {
      self.output.write_vlong(p_max_x as i64 - t.c_x as i64)?;
      self.output.write_vlong(p_max_y as i64 - t.c_y as i64)?;
    }
    Ok(())
  }

  /// Packs the child, component and edge flags into one byte. Bits 0 and 1
  /// mark the right and left subtrees. Bits 2 and 3 mark a point or a line,
  /// and both are clear for a triangle. Bits 4–6 mark boundary edges AB, BC and CA.
  fn write_header(&mut self, node: &TreeNode) -> Result<()> {
    let mut header = 0x00;
    // Write left / right subtree.
    if node.right.is_some() {
      header |= 0x01;
    }
    if node.left.is_some() {
      header |= 0x02;
    }

    // Write type.
    if node.triangle.type_ == DecodedTriangleType::Point {
      header |= 0x04;
    } else if node.triangle.type_ == DecodedTriangleType::Line {
      header |= 0x08;
    }

    // Write edges belonging to the original shape.
    if node.triangle.ab {
      header |= 0x10;
    }
    if node.triangle.bc {
      header |= 0x20;
    }
    if node.triangle.ca {
      header |= 0x40;
    }

    self.output.write_vint(header)
  }

  /// Write min_x, min_y, max_x and max_y as deltas from the corresponding parent maximum.
  fn write_bounds(&mut self, node: &TreeNode, parent: &TreeNode) -> Result<()> {
    self
      .output
      .write_vlong(parent.max_x as i64 - node.min_x as i64)?;
    self
      .output
      .write_vlong(parent.max_y as i64 - node.min_y as i64)?;
    self
      .output
      .write_vlong(parent.max_x as i64 - node.max_x as i64)?;
    self
      .output
      .write_vlong(parent.max_y as i64 - node.max_y as i64)
  }
}

/// ByteArrayDataInput keeps the complete backing array and a separate cursor.
#[derive(Default)]
struct DocValueBytes<B>(BytesRef<B>);

impl<B: ByteSource> ByteSource for DocValueBytes<B> {
  fn as_slice(&self) -> &[u8] {
    self.0.bytes.as_slice()
  }
}

/// Reads values from a shape doc values field.
struct Reader<B> {
  /// Cursor over the encoded shape stored in the binary doc value.
  data: ByteArrayDataInput<DocValueBytes<B>>,
  bbox: BBox,
}

impl<B: ByteSource> Reader<B> {
  fn new(binary_value: BytesRef<B>) -> Self {
    let offset = binary_value.offset;
    let length = binary_value.length;
    let data = ByteArrayDataInput::with_range(DocValueBytes(binary_value), offset, length);
    // Initialize scratch instances.
    let bbox = BBox::new(i32::MAX, -i32::MAX, i32::MAX, -i32::MAX);
    Self { data, bbox }
  }
}

impl<B: ByteSource + Clone> Clone for Reader<B> {
  fn clone(&self) -> Self {
    let value = &self.data.bytes.0;
    Self::new(BytesRef {
      bytes: value.bytes.clone(),
      offset: value.offset,
      length: value.length,
    })
  }
}

impl<B: ByteSource> Reader<B> {
  /// Rewinds to the start of the backing array, even for a nonzero initial offset.
  fn rewind(&mut self) {
    self.data.rewind();
  }

  /// Reads the component bounding box.
  fn read_bbox(&mut self) -> Result<EncodedRectangle> {
    // Translate back from positive values.
    let min_x = self
      .data
      .read_vlong()?
      .wrapping_add(i32::MIN as i64)
      .try_convert()?;
    let max_x = self
      .data
      .read_vlong()?
      .wrapping_add(i32::MIN as i64)
      .try_convert()?;
    let min_y = self
      .data
      .read_vlong()?
      .wrapping_add(i32::MIN as i64)
      .try_convert()?;
    let max_y = self
      .data
      .read_vlong()?
      .wrapping_add(i32::MIN as i64)
      .try_convert()?;
    Ok(self.bbox.reset(min_x, max_x, min_y, max_y))
  }

  /// Resets the scratch bounding box.
  fn reset_bbox(&mut self, min_x: i32, max_x: i32, min_y: i32, max_y: i32) -> EncodedRectangle {
    self.bbox.reset(min_x, max_x, min_y, max_y)
  }
}

impl<B> Display for Reader<B> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    self.data.fmt(f)
  }
}

impl<B> DataInputExt for Reader<B> {}

impl<B: ByteSource> DataInput for Reader<B> {
  fn read_byte(&mut self) -> Result<u8> {
    self.data.read_byte()
  }

  fn get_bytes(&mut self, len: usize) -> Result<Cow<'_, [u8]>> {
    self.data.get_bytes(len)
  }

  fn read_bytes(&mut self, b: &mut [u8], offset: usize, len: usize) -> Result<()> {
    self.data.read_bytes(b, offset, len)
  }

  fn read_group_vint(&mut self, dst: &mut [i32], offset: usize) -> Result<()> {
    GroupVIntUtil::read_group_vint_i32(self, dst, offset)
  }

  fn skip_bytes(&mut self, num_bytes: i64) -> Result<()> {
    self.data.skip_bytes(num_bytes)
  }
}

struct Header;
impl Header {
  /// Decodes the point and line flags. A triangle needs neither flag.
  fn read_type(bits: i32) -> DecodedTriangleType {
    if bits & 0x04 == 0x04 {
      return DecodedTriangleType::Point; // _____1__ : point
    }
    if bits & 0x08 == 0x08 {
      return DecodedTriangleType::Line; // ____1___ : line
    }
    debug_assert_eq!(
      bits & 0x0c,
      0,
      "invalid component type in ShapeDocValuesField"
    );
    DecodedTriangleType::Triangle // ________ : triangle
  }

  /// Returns whether the left child is present in the serialized tree.
  fn read_has_left_subtree(bits: i32) -> bool {
    bits & 0x02 == 0x02 // ______1_ : left subtree is present
  }

  /// Returns whether the right child is present in the serialized tree.
  fn read_has_right_subtree(bits: i32) -> bool {
    bits & 0x01 == 0x01 // _______1 : right subtree is present
  }
}

struct BBox {
  rect: EncodedRectangle,
}

impl BBox {
  fn new(min_x: i32, max_x: i32, min_y: i32, max_y: i32) -> Self {
    Self {
      rect: EncodedRectangle::new(min_x, max_x, min_y, max_y, false),
    }
  }

  /// Resets bounding box values.
  fn reset(&mut self, min_x: i32, max_x: i32, min_y: i32, max_y: i32) -> EncodedRectangle {
    self.rect.min_x = min_x;
    self.rect.max_x = max_x;
    self.rect.min_y = min_y;
    self.rect.max_y = max_y;
    self.rect.wraps_coordinate_system = false;
    self.rect
  }
}

/// Tree traversal and relation methods for the shape.
struct ShapeComparator<E, B> {
  dv_reader: Reader<B>,
  encoder: PhantomData<E>,
  number_of_terms: i32,
  // The encoded bounding box is the reader's scratch rectangle. The separate
  // geometry returned by get_bounding_box is computed once during construction.
  centroid_x: i32,
  centroid_y: i32,
  highest_dimension: DecodedTriangleType,
}

impl<E: Encoder, B: ByteSource> ShapeComparator<E, B> {
  fn new(binary_value: BytesRef<B>) -> Result<Self> {
    let mut dv_reader = Reader::new(binary_value);
    let version = dv_reader.read_byte()?;
    debug_assert_eq!(version, VERSION);
    let number_of_terms = dv_reader.read_vint()?;
    dv_reader.read_bbox()?;
    let centroid_x = dv_reader
      .read_vlong()?
      .wrapping_add(i32::MIN as i64)
      .try_convert()?;
    let centroid_y = dv_reader
      .read_vlong()?
      .wrapping_add(i32::MIN as i64)
      .try_convert()?;
    let highest_dimension = match dv_reader.read_vint()? {
      0 => DecodedTriangleType::Point,
      1 => DecodedTriangleType::Line,
      2 => DecodedTriangleType::Triangle,
      index => {
        return Err(LuceneError::array_index_out_of_bounds(format!(
          "Index {index} out of bounds for length 3"
        )));
      },
    };
    dv_reader.rewind();
    Ok(Self {
      dv_reader,
      encoder: PhantomData,
      number_of_terms,
      centroid_x,
      centroid_y,
      highest_dimension,
    })
  }

  fn number_of_terms(&self) -> i32 {
    self.number_of_terms
  }

  fn get_min_x(&self) -> i32 {
    self.dv_reader.bbox.rect.min_x
  }

  fn get_min_y(&self) -> i32 {
    self.dv_reader.bbox.rect.min_y
  }

  fn get_max_x(&self) -> i32 {
    self.dv_reader.bbox.rect.max_x
  }

  fn get_max_y(&self) -> i32 {
    self.dv_reader.bbox.rect.max_y
  }

  fn get_highest_dimension(&self) -> DecodedTriangleType {
    self.highest_dimension
  }

  fn get_centroid_x(&self) -> i32 {
    self.centroid_x
  }

  fn get_centroid_y(&self) -> i32 {
    self.centroid_y
  }

  fn skip_centroid(&mut self) -> Result<()> {
    self.dv_reader.read_vlong()?;
    self.dv_reader.read_vlong()?;
    Ok(())
  }

  fn skip_highest_dimension(&mut self) -> Result<()> {
    self.dv_reader.read_vint()?;
    Ok(())
  }

  /// Classifies the root box first. If it crosses the query boundary,
  /// search the components for an intersection. The first hit yields
  /// `CellCrossesQuery` and exhausting the tree yields `CellOutsideQuery`.
  /// Only the root box test can return `CellInsideQuery`. The cursor rewinds
  /// on exit, but the scratch bounds may still describe a descendant.
  fn relate<C: Component2D>(&mut self, query: &C) -> Result<Relation> {
    let result = (|| {
      // Skip version.
      self.dv_reader.read_byte()?;
      // Skip number of terms.
      self.dv_reader.read_vint()?;
      // Read bbox.
      let bbox = self.dv_reader.read_bbox()?;
      let t_min_x = bbox.min_x;
      let t_max_x = bbox.max_x;
      let t_max_y = bbox.max_y;

      // Relate the query to the shape bounding box.
      let mut r = query.relate(
        E::decode_x(bbox.min_x),
        E::decode_x(bbox.max_x),
        E::decode_y(bbox.min_y),
        E::decode_y(bbox.max_y),
      )?;
      if r != Relation::CellCrossesQuery {
        return Ok(r);
      }

      // Traverse the tessellation tree.
      // Skip the centroid and highest dimension.
      self.skip_centroid()?;
      self.skip_highest_dimension()?;
      // Get the header.
      let header_bits = self.dv_reader.read_vint()?;
      let x = (t_max_x as i64)
        .wrapping_sub(self.dv_reader.read_vlong()?)
        .try_convert()?;
      // Relate the component.
      if self.relate_component(
        Header::read_type(header_bits),
        bbox,
        t_max_x,
        t_max_y,
        E::decode_x(x),
        query,
      )? == Relation::CellCrossesQuery
      {
        return Ok(Relation::CellCrossesQuery);
      }
      r = Relation::CellOutsideQuery;

      // Recurse the left subtree.
      if Header::read_has_left_subtree(header_bits) {
        let size = self.dv_reader.read_vint()?;
        r = self.relate_node(query, false, t_max_x, t_max_y, size)?;
        if r == Relation::CellCrossesQuery {
          return Ok(Relation::CellCrossesQuery);
        }
      }
      // Recurse the right subtree.
      #[allow(clippy::collapsible_if, reason = "Keep the Java branch order explicit")]
      if Header::read_has_right_subtree(header_bits) {
        if query.get_max_x() >= E::decode_x(t_min_x) {
          let size = self.dv_reader.read_vint()?;
          r = self.relate_node(query, false, t_max_x, t_max_y, size)?;
          if r == Relation::CellCrossesQuery {
            return Ok(Relation::CellCrossesQuery);
          }
        }
      }
      Ok(r)
    })();
    // Rewind on every exit, including errors and short-circuit matches.
    self.dv_reader.rewind();
    result
  }

  /// Recursively traverses the tree to compute the relation to the query component.
  fn relate_node<C: Component2D>(
    &mut self,
    query_component2d: &C,
    split_x: bool,
    p_max_x: i32,
    p_max_y: i32,
    mut node_size: i32,
  ) -> Result<Relation> {
    // Mark the position to subtract the bounding box and header from the node byte size.
    let pre_pos = self.dv_reader.data.get_position();
    // Read the minX and minY.
    let t_min_x = (p_max_x as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    let t_min_y = (p_max_y as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    // Read the maxX and maxY.
    let t_max_x = (p_max_x as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    let t_max_y = (p_max_y as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    // Read the header.
    let header_bits = self.dv_reader.read_vint()?;
    // Subtract the bbox and header byte size to get the remaining node byte size.
    node_size =
      node_size.wrapping_sub((self.dv_reader.data.get_position() - pre_pos).try_convert()?);

    // A query starting beyond either subtree maximum cannot reach this node or its children.
    if query_component2d.get_min_x() > E::decode_x(t_max_x)
      || query_component2d.get_min_y() > E::decode_y(t_max_y)
    {
      // Now skip the entire subtree.
      self.dv_reader.skip_bytes(node_size as i64)?;
      return Ok(Relation::CellOutsideQuery);
    }

    // Traverse the tessellation tree.
    let x = (p_max_x as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    // The component-specific reader decodes the first vertex's y coordinate.
    let bbox = self
      .dv_reader
      .reset_bbox(t_min_x, t_max_x, t_min_y, t_max_y);
    // Relate the component.
    if self.relate_component(
      Header::read_type(header_bits),
      bbox,
      p_max_x,
      p_max_y,
      E::decode_x(x),
      query_component2d,
    )? == Relation::CellCrossesQuery
    {
      return Ok(Relation::CellCrossesQuery);
    }
    // Traverse left subtree.
    if Header::read_has_left_subtree(header_bits) {
      let size = self.dv_reader.read_vint()?;
      if self.relate_node(query_component2d, !split_x, t_max_x, t_max_y, size)?
        == Relation::CellCrossesQuery
      {
        return Ok(Relation::CellCrossesQuery);
      }
    }
    // Traverse right subtree.
    if Header::read_has_right_subtree(header_bits) {
      let size = self.dv_reader.read_vint()?;
      if (!split_x && query_component2d.get_max_y() >= E::decode_y(t_min_y))
        || (split_x && query_component2d.get_max_x() >= E::decode_x(t_min_x))
      {
        if self.relate_node(query_component2d, !split_x, t_max_x, t_max_y, size)?
          == Relation::CellCrossesQuery
        {
          return Ok(Relation::CellCrossesQuery);
        }
      } else {
        // The query ends before this subtree starts along the current split axis.
        self.dv_reader.skip_bytes(size as i64)?;
      }
    }
    Ok(Relation::CellOutsideQuery)
  }

  /// The caller decoded the first x coordinate. Read the remaining coordinates
  /// for this component type and return a crossing relation on intersection.
  fn relate_component<C: Component2D>(
    &mut self,
    type_: DecodedTriangleType,
    bbox: EncodedRectangle,
    p_max_x: i32,
    p_max_y: i32,
    x: f64,
    query_component2d: &C,
  ) -> Result<Relation> {
    let r = match type_ {
      DecodedTriangleType::Point => self.relate_point(bbox, p_max_y, x, query_component2d)?,
      DecodedTriangleType::Line => {
        self.relate_line(bbox, p_max_x, p_max_y, x, query_component2d)?
      },
      DecodedTriangleType::Triangle => {
        self.relate_triangle(bbox, p_max_x, p_max_y, x, query_component2d)?
      },
    };
    if r == Relation::CellCrossesQuery {
      return Ok(Relation::CellCrossesQuery);
    }
    Ok(Relation::CellOutsideQuery)
  }

  fn relate_point<C: Component2D>(
    &mut self,
    _bbox: EncodedRectangle,
    p_max_y: i32,
    ax: f64,
    query: &C,
  ) -> Result<Relation> {
    let y = (p_max_y as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    if query.contains(ax, E::decode_y(y)) {
      return Ok(Relation::CellCrossesQuery);
    }
    Ok(Relation::CellOutsideQuery)
  }

  fn relate_line<C: Component2D>(
    &mut self,
    _bbox: EncodedRectangle,
    p_max_x: i32,
    p_max_y: i32,
    ax: f64,
    query: &C,
  ) -> Result<Relation> {
    let ay = (p_max_y as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    let bx = E::decode_x(
      (p_max_x as i64)
        .wrapping_sub(self.dv_reader.read_vlong()?)
        .try_convert()?,
    );
    let by = (p_max_y as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    if query.intersects_line_values(ax, E::decode_y(ay), bx, E::decode_y(by)) {
      return Ok(Relation::CellCrossesQuery);
    }
    Ok(Relation::CellOutsideQuery)
  }

  fn relate_triangle<C: Component2D>(
    &mut self,
    _bbox: EncodedRectangle,
    p_max_x: i32,
    p_max_y: i32,
    ax: f64,
    query_component2d: &C,
  ) -> Result<Relation> {
    let ay = (p_max_y as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    let bx = E::decode_x(
      (p_max_x as i64)
        .wrapping_sub(self.dv_reader.read_vlong()?)
        .try_convert()?,
    );
    let by = (p_max_y as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    let cx = E::decode_x(
      (p_max_x as i64)
        .wrapping_sub(self.dv_reader.read_vlong()?)
        .try_convert()?,
    );
    let cy = (p_max_y as i64)
      .wrapping_sub(self.dv_reader.read_vlong()?)
      .try_convert()?;
    if query_component2d.intersects_triangle_values(
      ax,
      E::decode_y(ay),
      bx,
      E::decode_y(by),
      cx,
      E::decode_y(cy),
    ) {
      return Ok(Relation::CellCrossesQuery);
    }
    Ok(Relation::CellOutsideQuery)
  }
}

/// Computes the variable long size in bytes.
pub(crate) fn vlong_size(i: i64) -> i32 {
  let mut i = i as u64;
  let mut size = 0;
  while i & !0x7f != 0 {
    i >>= 7;
    size += 1;
  }
  size + 1
}

/// Computes the variable integer size in bytes.
pub(crate) fn vint_size(i: i32) -> i32 {
  let mut i = i as u32;
  let mut size = 0;
  while i & !0x7f != 0 {
    i >>= 7;
    size += 1;
  }
  size + 1
}
