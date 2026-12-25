// [dcl.init.general]/16.6.1, [class.temporary]/4: `C{(C{})}` is one object,
// initialized by the parenthesized prvalue, and is destroyed exactly once,
// at the end of its full-expression or with the reference bound to it. kiln
// bound the temporary a second time and ran the destructor twice (WP-6087).
//@ expect: run
//@ std: c++20
//@ stdout: variable: 1 1/1 +|-
//@ stdout: direct: 1 1/1 +|-
//@ stdout: list: 1 1/1 +|-
//@ stdout: no parentheses: 1 1/1 +|-
//@ stdout: two pairs: 1 1/1 +|-
//@ stdout: nested: 1 1/1 +|-
//@ stdout: conditional: 1 1/1 +|-
//@ stdout: arms: 1 1/1 +|-
//@ stdout: call: 6 1/1 +|-
//@ stdout: comma: 1 1/1 +|-
//@ stdout: cast: 1 1/1 +|-
//@ stdout: cast of it: 1 1/1 +|-
//@ stdout: derived: 1 2/2 +m-|-
//@ stdout: argument: 1 1/1 +|-|
//@ stdout: const &: 1 1/1 +|-|
//@ stdout: &&: 1 1/1 +|-|
//@ stdout: return: 7 1/1 +-|
//@ stdout: return list: 7 1/1 +-|
//@ stdout: receiver: 3 2/2 ++--|
//@ stdout: discarded: 0 1/1 +-|
//@ stdout: new: 1 1/1 +-|
//@ stdout: new array: 2 2/2 ++--|
//@ stdout: array: 2 2/2 ++|--
//@ stdout: members: 4 4/4 ++++|----
//@ stdout: throw: 1 1/1 +-|
//@ stdout: bound &&: 1 1/1 +||-
//@ stdout: bound const &: 1 1/1 +||-
//@ stdout: bound member: 1 1/1 +||-
//@ stdout: capture: 1 1/1 +||-
//@ stdout: template
//@ stdout: variable: 1 1/1 +|-
//@ stdout: direct: 1 1/1 +|-
//@ stdout: list: 1 1/1 +|-
//@ stdout: no parentheses: 1 1/1 +|-
//@ stdout: two pairs: 1 1/1 +|-
//@ stdout: nested: 1 1/1 +|-
//@ stdout: conditional: 1 1/1 +|-
//@ stdout: arms: 1 1/1 +|-
//@ stdout: call: 6 1/1 +|-
//@ stdout: comma: 1 1/1 +|-
//@ stdout: cast: 1 1/1 +|-
//@ stdout: cast of it: 1 1/1 +|-
//@ stdout: derived: 1 2/2 +m-|-
//@ stdout: argument: 1 1/1 +|-|
//@ stdout: const &: 1 1/1 +|-|
//@ stdout: &&: 1 1/1 +|-|
//@ stdout: return: 7 1/1 +-|
//@ stdout: return list: 7 1/1 +-|
//@ stdout: receiver: 3 2/2 ++--|
//@ stdout: discarded: 0 1/1 +-|
//@ stdout: new: 1 1/1 +-|
//@ stdout: new array: 2 2/2 ++--|
//@ stdout: array: 2 2/2 ++|--
//@ stdout: members: 4 4/4 ++++|----
//@ stdout: throw: 1 1/1 +-|
//@ stdout: bound &&: 1 1/1 +||-
//@ stdout: bound const &: 1 1/1 +||-
//@ stdout: bound member: 1 1/1 +||-
//@ stdout: capture: 1 1/1 +||-
#include "Inputs/braced-parenthesized-temporary.h"
