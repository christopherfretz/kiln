// [class.temporary]/4: before C++17 `C{(C{})}` moves the element, and each
// of the two objects is destroyed exactly once. The compiler may elide the
// move ([class.copy]/31), so the test turns that off. The C++17 forms, one
// object each, are in the files beside this one (WP-6087).
//@ expect: run
//@ std: c++14
//@ args: -fno-elide-constructors
//@ stdout: variable: 1 3/3 +mm--|-
//@ stdout: direct: 1 3/3 +mm--|-
//@ stdout: list: 1 3/3 +mm--|-
//@ stdout: no parentheses: 1 3/3 +mm--|-
//@ stdout: two pairs: 1 3/3 +mm--|-
//@ stdout: nested: 1 4/4 +mmm---|-
//@ stdout: conditional: 1 4/4 +mmm---|-
//@ stdout: arms: 1 4/4 +mmm---|-
//@ stdout: call: 6 4/4 +m-mm--|-
//@ stdout: comma: 1 3/3 +mm--|-
//@ stdout: cast: 1 4/4 +mmm---|-
//@ stdout: cast of it: 1 4/4 +mmm---|-
//@ stdout: derived: 1 3/3 +mm--|-
//@ stdout: argument: 1 3/3 +mm|---|
//@ stdout: const &: 1 2/2 +m|--|
//@ stdout: &&: 1 2/2 +m|--|
//@ stdout: return: 7 3/3 +mm---|
//@ stdout: return list: 7 3/3 +mm---|
//@ stdout: receiver: 3 4/4 +m+m----|
//@ stdout: discarded: 0 2/2 +m--|
//@ stdout: new: 1 3/3 +mm---|
//@ stdout: new array: 2 6/6 +mm+mm------|
//@ stdout: array: 2 6/6 +mm+mm----|--
//@ stdout: members: 4 12/12 +mm--+mm--+mm+mm----|----
//@ stdout: throw: 1 3/3 +mm---|
//@ stdout: bound &&: 1 2/2 +m-||-
//@ stdout: bound const &: 1 2/2 +m-||-
//@ stdout: bound member: 1 2/2 +m-||-
//@ stdout: capture: 1 4/4 +mmm---||-
//@ stdout: template
//@ stdout: variable: 1 3/3 +mm--|-
//@ stdout: direct: 1 3/3 +mm--|-
//@ stdout: list: 1 3/3 +mm--|-
//@ stdout: no parentheses: 1 3/3 +mm--|-
//@ stdout: two pairs: 1 3/3 +mm--|-
//@ stdout: nested: 1 4/4 +mmm---|-
//@ stdout: conditional: 1 4/4 +mmm---|-
//@ stdout: arms: 1 4/4 +mmm---|-
//@ stdout: call: 6 4/4 +m-mm--|-
//@ stdout: comma: 1 3/3 +mm--|-
//@ stdout: cast: 1 4/4 +mmm---|-
//@ stdout: cast of it: 1 4/4 +mmm---|-
//@ stdout: derived: 1 3/3 +mm--|-
//@ stdout: argument: 1 3/3 +mm|---|
//@ stdout: const &: 1 2/2 +m|--|
//@ stdout: &&: 1 2/2 +m|--|
//@ stdout: return: 7 3/3 +mm---|
//@ stdout: return list: 7 3/3 +mm---|
//@ stdout: receiver: 3 4/4 +m+m----|
//@ stdout: discarded: 0 2/2 +m--|
//@ stdout: new: 1 3/3 +mm---|
//@ stdout: new array: 2 6/6 +mm+mm------|
//@ stdout: array: 2 6/6 +mm+mm----|--
//@ stdout: members: 4 12/12 +mm--+mm--+mm+mm----|----
//@ stdout: throw: 1 3/3 +mm---|
//@ stdout: bound &&: 1 2/2 +m-||-
//@ stdout: bound const &: 1 2/2 +m-||-
//@ stdout: bound member: 1 2/2 +m-||-
//@ stdout: capture: 1 4/4 +mmm---||-
#include "Inputs/braced-parenthesized-temporary.h"
