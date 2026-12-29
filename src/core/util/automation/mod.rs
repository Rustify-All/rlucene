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
/*
 * dk.brics.automaton
 *
 * Copyright (c) 2001-2009 Anders Moeller
 * All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 * 3. The name of the author may not be used to endorse or promote products
 *    derived from this software without specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND ANY EXPRESS OR
 * IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
 * OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
 * IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY DIRECT, INDIRECT,
 * INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
 * NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
 * DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
 * THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
 * THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

//! Finite-state automata for regular expressions.
//!
//! Deterministic and nondeterministic finite automata (DFAs and NFAs) operate over
//! a Unicode alphabet and support all standard and several nonstandard regular
//! expression operations. The most common entry points are
//! [`automaton::Automaton`] and [`reg_exp::RegExp`].
//!
//! See the [dk.brics.automaton home page](http://www.brics.dk/automaton/) for
//! more information.
//!
//! This API is experimental.

pub mod automata;
pub mod automaton;
pub mod automaton_provider;
pub mod byte_run_automaton;
pub mod byte_runnable;
pub mod character_run_automaton;
pub mod compiled_automaton;
pub mod finite_strings_iterator;
#[cfg(test)]
mod frozen_int_set;
pub(crate) mod int_set;
pub(crate) mod lev1_parametric_description;
pub(crate) mod lev1t_parametric_description;
pub(crate) mod lev2_parametric_description;
pub(crate) mod lev2t_parametric_description;
pub mod levenshtein_automata;
pub mod limited_finite_strings_iterator;
pub mod nfa_run_automaton;
pub mod operations;
pub mod reg_exp;
pub mod run_automaton;
pub mod state_pair;
pub(crate) mod state_set;
pub(crate) mod strings_to_automaton;
pub mod transition;
pub mod transition_accessor;
pub(crate) mod utf32_to_utf8;
