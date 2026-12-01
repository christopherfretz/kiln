// marks-pch.cpp's prefix included as text (spec/ast.md §18.16.5): the same
// golden (the two files keep their code on the same lines).
//@ written-refs: marks-pch.refs
//@ args: -fkiln-written-ref-marks
#include "Inputs/marks_pch.h"
//
//
//
int use() { return mp::call(1) + mp::S().get(); }
