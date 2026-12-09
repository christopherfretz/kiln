// [basic.def.odr], [over.match.funcs], [expr.new], [basic.stc.dynamic.allocation]:
// redeclarations of an allocation or deallocation function template (global or
// class-member, including `operator new[]` / `operator delete[]`, matching
// placement `operator delete`, friend-then-global declarations, and later
// redeclarations adding default template arguments) denote one template and
// must not cause ambiguity, while distinct templates (differing in signature
// or constraints) remain distinct candidates (WP-4813).
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ stdout: global 1 1
//@ stdout: fnptr 1
//@ stdout: defarg 8
//@ stdout: arr 1 1
//@ stdout: friend 1
//@ stdout: class 1 1 1 1
//@ stdout: tmplclass 1 1
//@ stdout: using 1 1
//@ stdout: diamond 1
//@ stdout: constrained 4 8
#include <cstddef>
#include <cstdio>
#include <cstdlib>

struct GlobalTag { int n = 0; int d = 0; };
template <class T> void* operator new(std::size_t n, T& tag);
template <class T> void* operator new(std::size_t n, T& tag) {
  ++tag.n;
  return std::malloc(n);
}
template <class T> void operator delete(void* p, T& tag);
template <class T> void operator delete(void* p, T& tag) {
  ++tag.d;
  std::free(p);
}
static_assert(noexcept(::operator delete((void*)0, *(GlobalTag*)0)));

// Function-pointer parameter with a third redeclaration adding a default
// template argument.
int fnptr_calls = 0;
template <class T> void* operator new(std::size_t n, void (*)(T));
template <class T> void* operator new(std::size_t n, void (*)(T)) {
  ++fnptr_calls;
  return std::malloc(n);
}
template <class T = long> void* operator new(std::size_t n, void (*)(T));
void fnptr_target(int) {}

// Default function argument on first declaration + default template argument
// added on third redeclaration.
struct DefTag {};
int defarg_size = 0;
template <class T> void* operator new(std::size_t n, DefTag, T* = nullptr);
template <class T> void* operator new(std::size_t n, DefTag, T*) {
  defarg_size = static_cast<int>(sizeof(T));
  return std::malloc(n);
}
template <class T = long long> void* operator new(std::size_t n, DefTag, T*);

// Array placement new/delete templates declared then defined.
struct ArrTag { int n = 0; int d = 0; };
template <class T> void* operator new[](std::size_t n, T& tag, int);
template <class T> void* operator new[](std::size_t n, T& tag, int) {
  ++tag.n;
  return std::malloc(n);
}
template <class T> void operator delete[](void* p, T& tag, int);
template <class T> void operator delete[](void* p, T& tag, int) {
  ++tag.d;
  std::free(p);
}

// Friend declaration of global placement operator delete template followed by
// its global definition (implicit noexcept must agree).
struct FriendTag { int d = 0; };
struct FriendHost {
  template <class T> friend void operator delete(void* p, T* tag, FriendTag*);
};
template <class T> void* operator new(std::size_t n, T*, FriendTag*);
template <class T> void* operator new(std::size_t n, T*, FriendTag*) {
  return std::malloc(n);
}
template <class T> void operator delete(void* p, T*, FriendTag* ft) {
  ++ft->d;
  std::free(p);
}

// Class-member placement new/delete/new[]/delete[] templates defined out-of-line.
int c_new = 0, c_del = 0, c_anew = 0, c_adel = 0;
struct MemberOps {
  MemberOps(bool fail = false) { if (fail) throw 1; }
  template <class T> static void* operator new(std::size_t n, T);
  template <class T> static void operator delete(void* p, T);
  template <class T> static void* operator new[](std::size_t n, T);
  template <class T> static void operator delete[](void* p, T);
  static void operator delete(void* p) { std::free(p); }
  static void operator delete[](void* p) { std::free(p); }
};
template <class T> void* MemberOps::operator new(std::size_t n, T) {
  ++c_new;
  return std::malloc(n);
}
template <class T> void MemberOps::operator delete(void* p, T) {
  ++c_del;
  std::free(p);
}
template <class T> void* MemberOps::operator new[](std::size_t n, T) {
  ++c_anew;
  return std::malloc(n);
}
template <class T> void MemberOps::operator delete[](void* p, T) {
  ++c_adel;
  std::free(p);
}

// Class-template member placement new/delete templates defined out-of-line.
int tc_new = 0, tc_del = 0;
template <class U>
struct TmplMemberOps {
  TmplMemberOps(bool fail = false) { if (fail) throw 1; }
  template <class T> static void* operator new(std::size_t n, T);
  template <class T> static void operator delete(void* p, T);
  static void operator delete(void* p) { std::free(p); }
};
template <class U> template <class T>
void* TmplMemberOps<U>::operator new(std::size_t n, T) {
  ++tc_new;
  return std::malloc(n);
}
template <class U> template <class T>
void TmplMemberOps<U>::operator delete(void* p, T) {
  ++tc_del;
  std::free(p);
}

// Inherited member placement new/delete via using-declarations.
int u_new = 0, u_del = 0;
struct UsingBase {
  template <class T> static void* operator new(std::size_t n, T);
  template <class T> static void operator delete(void* p, T);
};
template <class T> void* UsingBase::operator new(std::size_t n, T) {
  ++u_new;
  return std::malloc(n);
}
template <class T> void UsingBase::operator delete(void* p, T) {
  ++u_del;
  std::free(p);
}
struct UsingDerived : UsingBase {
  using UsingBase::operator new;
  using UsingBase::operator delete;
  UsingDerived(bool fail = false) { if (fail) throw 1; }
};

// Virtual base diamond sharing one member operator new template.
int v_new = 0;
struct VBase {
  template <class T> static void* operator new(std::size_t n, T);
  static void operator delete(void* p) { std::free(p); }
};
template <class T> void* VBase::operator new(std::size_t n, T) {
  ++v_new;
  return std::malloc(n);
}
struct VLeft : virtual VBase {};
struct VRight : virtual VBase {};
struct VDiamond : VLeft, VRight {};

// Distinct templates differing only in constraints, each declared then defined.
struct ConTag {};
int con_picked = 0;
template <class T> requires (sizeof(T) == 4)
void* operator new(std::size_t n, ConTag, T);
template <class T> requires (sizeof(T) == 4)
void* operator new(std::size_t n, ConTag, T) {
  con_picked = 4;
  return std::malloc(n);
}
template <class T> requires (sizeof(T) == 8)
void* operator new(std::size_t n, ConTag, T);
template <class T> requires (sizeof(T) == 8)
void* operator new(std::size_t n, ConTag, T) {
  con_picked = 8;
  return std::malloc(n);
}

struct Throws { Throws() { throw 1; } };

int main() {
  GlobalTag gt;
  try { new (gt) Throws; } catch (int) {}
  std::printf("global %d %d\n", gt.n, gt.d);

  int* p1 = new (&fnptr_target) int(1);
  std::free(p1);
  std::printf("fnptr %d\n", fnptr_calls);

  int* p2 = new (DefTag{}) int(2);
  std::free(p2);
  std::printf("defarg %d\n", defarg_size);

  ArrTag at;
  try { new (at, 1) Throws[2]; } catch (int) {}
  std::printf("arr %d %d\n", at.n, at.d);

  FriendTag ft;
  try { new (&gt, &ft) Throws; } catch (int) {}
  std::printf("friend %d\n", ft.d);

  try { new (1) MemberOps(true); } catch (int) {}
  try { new (1) MemberOps[2]{ MemberOps(true), MemberOps(false) }; } catch (int) {}
  std::printf("class %d %d %d %d\n", c_new, c_del, c_anew, c_adel);

  try { new (1) TmplMemberOps<int>(true); } catch (int) {}
  std::printf("tmplclass %d %d\n", tc_new, tc_del);

  try { new (1) UsingDerived(true); } catch (int) {}
  std::printf("using %d %d\n", u_new, u_del);

  VDiamond* vd = new (1) VDiamond;
  delete vd;
  std::printf("diamond %d\n", v_new);

  int* c4 = new (ConTag{}, 1) int(0);
  int r4 = con_picked;
  std::free(c4);
  int* c8 = new (ConTag{}, 1LL) int(0);
  int r8 = con_picked;
  std::free(c8);
  std::printf("constrained %d %d\n", r4, r8);
}
