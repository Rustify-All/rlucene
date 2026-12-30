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
use crate::core::store::NativeFSLock;
use crate::core::store::no_lock_factory::NoLock;
use crate::core::store::simple_fs_lock_factory::SimpleFSLock;
use crate::core::store::single_instance_lock_factory::SingleInstanceLock;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use std::fmt::{Display, Formatter};

/// An internal lock providing exclusive access to a named resource.
///
/// # Example
///
/// ```text
/// let lock = directory.obtain_lock("my.lock")?;
/// // Perform the protected work.
/// lock.close()?;
/// ```
///
/// Call `close` to release the lock. A failure can require manual intervention,
/// for example if the lock was invalidated or permissions prevent removal of the
/// lock file. An implementation can report `LockReleaseFailed` in this case.
///
/// See [`Directory::obtain_lock`](crate::core::store::directory::Directory::obtain_lock).
pub trait Lock: Display + CloseableRef + Send + Sync {
  /// Best effort check that this lock is still valid. Locks could become
  /// invalidated externally for a number of reasons, such as if a user
  /// deletes the lock file manually or when a network filesystem is in
  /// use.
  ///
  /// # Errors
  /// Returns an error if the lock is no longer valid.
  fn ensure_valid(&self) -> Result<()>;
}

pub type DynLock = dyn Lock + Send + Sync;
pub type CustomLock = Box<DynLock>;
pub enum LockEnum {
  Single(SingleInstanceLock),
  Simple(SimpleFSLock),
  Native(NativeFSLock),
  Custom(CustomLock),
  NoLock(NoLock),
}
impl LockEnum {
  pub fn custom<L>(lock: L) -> Self
  where
    L: Lock + Send + Sync + 'static,
  {
    Self::Custom(Box::new(lock))
  }
}

impl Display for LockEnum {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Single(inner) => inner.fmt(f),
      Self::Simple(inner) => inner.fmt(f),
      Self::Native(inner) => inner.fmt(f),
      Self::Custom(inner) => inner.fmt(f),
      Self::NoLock(inner) => inner.fmt(f),
    }
  }
}

impl CloseableRef for LockEnum {
  /// Delegates release to the active lock implementation and propagates any error.
  fn close(&self) -> Result<()> {
    match self {
      Self::Single(inner) => inner.close(),
      Self::Simple(inner) => inner.close(),
      Self::Native(inner) => inner.close(),
      Self::Custom(inner) => inner.close(),
      Self::NoLock(inner) => inner.close(),
    }
  }
}

impl Lock for LockEnum {
  fn ensure_valid(&self) -> Result<()> {
    match self {
      Self::Single(inner) => inner.ensure_valid(),
      Self::Simple(inner) => inner.ensure_valid(),
      Self::Native(inner) => inner.ensure_valid(),
      Self::Custom(inner) => inner.ensure_valid(),
      Self::NoLock(inner) => inner.ensure_valid(),
    }
  }
}

macro_rules! either_lock {
    ($vis:vis $name:ident { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> Display for $name<$( $T ),+>
        where
            $( $T: Display ),+
        {
            fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
                match self {
                    $( Self::$Variant(inner) => inner.fmt(f), )+
                }
            }
        }

        impl<$( $T ),+> CloseableRef for $name<$( $T ),+>
        where
            $( $T: CloseableRef ),+
        {
            fn close(&self) -> Result<()> {
                match self {
                    $( Self::$Variant(inner) => inner.close(), )+
                }
            }
        }

        impl<$( $T ),+> Lock for $name<$( $T ),+>
        where
            $( $T: Lock ),+
        {
            fn ensure_valid(&self) -> Result<()> {
                match self {
                    $( Self::$Variant(inner) => inner.ensure_valid(), )+
                }
            }
        }
    };
}
either_lock!(pub LockEnum2 { A: A, B: B });
either_lock!(pub LockEnum3 { A: A, B: B, C: C });
