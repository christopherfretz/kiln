// [expr.new], [basic.stc.dynamic.allocation], [basic.stc.dynamic.deallocation],
// [class.free]: redeclarations of global allocation and deallocation functions
// across block-scope and friend declarations, and class-scope `operator new` /
// `operator delete` inherited through virtual diamond bases or `using`-
// declarations, denote a single entity and must be deduplicated in overload
// resolution (`find_operator_new_template`) and matching placement `operator
// delete` lookup (`matching_operator_delete`) rather than causing spurious
// ambiguity or skipping exception cleanup (WP-4852).
// Note: the `class_diamond` case (two class-scope `using`-declarators naming
// the same virtual-base member through distinct base qualifiers) relies on the
// documented `[namespace.udecl]/10` deviation kept for Clang compatibility
// (`spec/sema.md`, "Class scope").
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ stdout: place 1 1
//@ stdout: place_arr 1 1
//@ stdout: place_exact 1 1
//@ stdout: tmpl_friend 1 1
//@ stdout: tmpl_box 1 1
//@ stdout: tmpl_spec 1 1
//@ stdout: class_diamond 1 1
#include <cstddef>
#include <cstdio>
#include <cstdlib>

struct BaseTag {
  int n = 0;
  int d = 0;
};
struct DerivedTag : BaseTag {};

// Non-template global placement `operator new` / `operator delete` redeclared
// at block scope between global declaration and definition. Passing
// `DerivedTag&` requires a derived-to-base conversion, routing allocation
// through `find_operator_new_template` and throwing-ctor cleanup through
// `matching_operator_delete`.
void* operator new(std::size_t sz, BaseTag& t);
void operator delete(void* p, BaseTag& t) noexcept;
void* operator new[](std::size_t sz, BaseTag& t);
void operator delete[](void* p, BaseTag& t) noexcept;

void redecl_in_block() {
  void* operator new(std::size_t sz, BaseTag& t);
  void operator delete(void* p, BaseTag& t) noexcept;
  void* operator new[](std::size_t sz, BaseTag& t);
  void operator delete[](void* p, BaseTag& t) noexcept;
}

void* operator new(std::size_t sz, BaseTag& t) {
  ++t.n;
  return std::malloc(sz ? sz : 1);
}
void operator delete(void* p, BaseTag& t) noexcept {
  ++t.d;
  std::free(p);
}
void* operator new[](std::size_t sz, BaseTag& t) {
  ++t.n;
  return std::malloc(sz ? sz : 1);
}
void operator delete[](void* p, BaseTag& t) noexcept {
  ++t.d;
  std::free(p);
}

// Global placement function templates redeclared across non-template and
// class-template `friend` declarations, plus an explicit specialization.
struct TmplTag {
  int n = 0;
  int d = 0;
};
struct BoxTag {
  int n = 0;
  int d = 0;
};
struct SpecTag {
  int n = 0;
  int d = 0;
};
template <class T>
struct BoxWrap {
  T* p;
};
template <class T>
struct SpecWrap {
  T* p;
};

template <class Tag>
void* operator new(std::size_t sz, Tag* t);
template <class Tag>
void operator delete(void* p, Tag* t) noexcept;
struct FriendTmplNew {
  template <class Tag>
  friend void* operator new(std::size_t sz, Tag* t);
};
template <class Tag>
void* operator new(std::size_t sz, Tag* t) {
  ++t->n;
  return std::malloc(sz ? sz : 1);
}

struct FriendTmplDel {
  template <class Tag>
  friend void operator delete(void* p, Tag* t) noexcept;
};
template <class Tag>
void operator delete(void* p, Tag* t) noexcept {
  ++t->d;
  std::free(p);
}

template <class Tag>
void* operator new(std::size_t sz, BoxWrap<Tag> w);
template <class Tag>
void operator delete(void* p, BoxWrap<Tag> w) noexcept;
template <class C>
struct BoxFriend {
  template <class Tag>
  friend void* operator new(std::size_t sz, BoxWrap<Tag> w);
  template <class Tag>
  friend void operator delete(void* p, BoxWrap<Tag> w) noexcept;
};
template <class Tag>
void* operator new(std::size_t sz, BoxWrap<Tag> w) {
  ++w.p->n;
  return std::malloc(sz ? sz : 1);
}
template <class Tag>
void operator delete(void* p, BoxWrap<Tag> w) noexcept {
  ++w.p->d;
  std::free(p);
}

template <class Tag>
void* operator new(std::size_t sz, SpecWrap<Tag> w);
template <class Tag>
void operator delete(void* p, SpecWrap<Tag> w) noexcept;
template <class Tag>
void* operator new(std::size_t sz, SpecWrap<Tag> w) {
  ++w.p->n;
  return std::malloc(sz ? sz : 1);
}
template <class Tag>
void operator delete(void* p, SpecWrap<Tag> w) noexcept {
  w.p->d += 100;
  std::free(p);
}
template <>
void operator delete(void* p, SpecWrap<SpecTag> w) noexcept {
  ++w.p->d;
  std::free(p);
}

// Class-scope placement `operator new` / `operator delete` templates inherited
// along two `using`-declarations from a shared virtual base ([class.free]).
// Two class-scope `using`-declarators naming one member through different base
// qualifiers rely on the documented `[namespace.udecl]/10` Clang-compatibility
// deviation (`spec/sema.md`, "Class scope").
struct ClassTag {
  int n = 0;
  int d = 0;
};
struct VBaseAlloc {
  template <class Tag>
  static void* operator new(std::size_t sz, Tag* t) {
    ++t->n;
    return std::malloc(sz ? sz : 1);
  }
  template <class Tag>
  static void operator delete(void* p, Tag* t) noexcept {
    ++t->d;
    std::free(p);
  }
};
struct LeftAlloc : virtual VBaseAlloc {};
struct RightAlloc : virtual VBaseAlloc {};
struct DiamondThrow : LeftAlloc, RightAlloc {
  using LeftAlloc::operator new;
  using RightAlloc::operator new;
  using LeftAlloc::operator delete;
  using RightAlloc::operator delete;
  DiamondThrow() { throw 1; }
};

struct Thrower {
  int v;
  Thrower() : v(0) { throw 1; }
};

int main() {
  BoxFriend<int> box_i;
  BoxFriend<double> box_d;
  (void)box_i;
  (void)box_d;

  DerivedTag dt;
  try {
    (void)new (dt) Thrower();
  } catch (int) {
  }
  std::printf("place %d %d\n", dt.n, dt.d);

  DerivedTag dat;
  try {
    (void)new (dat) Thrower[2];
  } catch (int) {
  }
  std::printf("place_arr %d %d\n", dat.n, dat.d);

  BaseTag bt;
  try {
    (void)new (bt) Thrower();
  } catch (int) {
  }
  std::printf("place_exact %d %d\n", bt.n, bt.d);

  TmplTag tt;
  try {
    (void)new (&tt) Thrower();
  } catch (int) {
  }
  std::printf("tmpl_friend %d %d\n", tt.n, tt.d);

  BoxTag bxt;
  try {
    (void)new (BoxWrap<BoxTag>{&bxt}) Thrower();
  } catch (int) {
  }
  std::printf("tmpl_box %d %d\n", bxt.n, bxt.d);

  SpecTag st;
  try {
    (void)new (SpecWrap<SpecTag>{&st}) Thrower();
  } catch (int) {
  }
  std::printf("tmpl_spec %d %d\n", st.n, st.d);

  ClassTag ct;
  try {
    (void)new (&ct) DiamondThrow();
  } catch (int) {
  }
  std::printf("class_diamond %d %d\n", ct.n, ct.d);
}
