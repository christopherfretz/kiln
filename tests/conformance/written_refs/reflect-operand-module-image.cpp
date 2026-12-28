// The operands of `^^` through a module file's image (WP-5560, spec/ast.md
// §18.4.1, §18.10.2): the unit's entries keep their marks. A module file
// without an image replays the unit: reflect-operand-module-replay.cpp.
//@ module: reflect_operand_image_mod=Inputs/reflect_operand_image_mod.cppm
//@ two-step
//@ requires: bmi-image
//@ written-refs: reflect-operand-module-image.refs
//@ args: -freflection -fkiln-bmi-image
//@ std: c++26
//@ skip(clang): clang does not implement P2996 reflection
import reflect_operand_image_mod;
constexpr auto mf = ^^f, mn = ^^n, ma = ^^S::a, mt = ^^CT, mq = ^^n::x;
static_assert(sizeof(hf) == sizeof(int) * sizeof(mf) && sizeof(hq) == sizeof(hf));
