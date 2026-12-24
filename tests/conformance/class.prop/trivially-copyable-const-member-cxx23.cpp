// [class.prop]/1, [special]/6: a deleted or not selected copy or move member
// is not eligible and does not make a class non-trivially copyable. C++23;
// see the header (WP-6272).
//@ std: c++23
//@ oracle: gcc
//@ skip(clang): clang 19/22 count the deleted members, and have no __builtin_clear_padding
//@ strict-diags
#include "Inputs/trivially-copyable-const-member.h"
