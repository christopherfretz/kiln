// [dcl.inline]/6 (WP-4559) allows inline after a prior declaration and
// repeated inline declarations of an already inline variable.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags

extern int later_inline;
inline int later_inline = 1;
inline extern int later_inline;

inline extern int prior_inline;
int prior_inline = 2;
extern int prior_inline;
inline extern int prior_inline;

namespace N { inline namespace I { extern int member; } }
inline int N::member = 3;

struct Member {
  static int value;
  static constexpr int already_inline = 5;
};
inline int Member::value = 4;
inline constexpr int Member::already_inline;

int use() {
  return later_inline + prior_inline + N::I::member + Member::value + Member::already_inline;
}
