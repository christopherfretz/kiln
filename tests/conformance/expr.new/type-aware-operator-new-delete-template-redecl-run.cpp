// [expr.new], [expr.delete], [basic.stc.dynamic.deallocation]: declared-then-
// defined type-aware (`std::type_identity<T>`) `operator new` / `operator
// delete` (and array / placement) templates, both global and class-member
// (defined out-of-line), link into one redeclaration chain and instantiate
// their definitions for normal deletion and throwing-constructor cleanup
// (WP-4813).
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
//@ args: -Wno-ext-cxx-type-aware-allocators
//@ strict-diags
//@ stdout: global 2 2
//@ stdout: global_arr 2 2
//@ stdout: global_place 1 1 7
//@ stdout: member 2 2
//@ stdout: member_arr 2 2
//@ stdout: member_place 1 1 9
#include <cstdio>
#include <cstdlib>
#include <new>
#include <type_traits>

int g_new = 0, g_del = 0;
int g_anew = 0, g_adel = 0;
int g_pnew = 0, g_pdel = 0, g_pval = 0;

template <class T>
void *operator new(std::type_identity<T>, std::size_t n, std::align_val_t);
template <class T>
void *operator new(std::type_identity<T>, std::size_t n, std::align_val_t) {
  ++g_new;
  return std::malloc(n);
}

template <class T>
void operator delete(std::type_identity<T>, void *p, std::size_t, std::align_val_t);
template <class T>
void operator delete(std::type_identity<T>, void *p, std::size_t, std::align_val_t) {
  ++g_del;
  std::free(p);
}

template <class T>
void *operator new[](std::type_identity<T>, std::size_t n, std::align_val_t);
template <class T>
void *operator new[](std::type_identity<T>, std::size_t n, std::align_val_t) {
  ++g_anew;
  return std::malloc(n);
}

template <class T>
void operator delete[](std::type_identity<T>, void *p, std::size_t, std::align_val_t);
template <class T>
void operator delete[](std::type_identity<T>, void *p, std::size_t, std::align_val_t) {
  ++g_adel;
  std::free(p);
}

template <class T>
void *operator new(std::type_identity<T>, std::size_t n, std::align_val_t, int k);
template <class T>
void *operator new(std::type_identity<T>, std::size_t n, std::align_val_t, int k) {
  ++g_pnew;
  g_pval = k;
  return std::malloc(n);
}

template <class T>
void operator delete(std::type_identity<T>, void *p, std::size_t, std::align_val_t, int k);
template <class T>
void operator delete(std::type_identity<T>, void *p, std::size_t, std::align_val_t, int k) {
  ++g_pdel;
  g_pval = k;
  std::free(p);
}

struct GlobalObj {
  int x = 1;
  GlobalObj(bool fail = false) { if (fail) throw 1; }
  ~GlobalObj();
};
GlobalObj::~GlobalObj() {}

int m_new = 0, m_del = 0;
int m_anew = 0, m_adel = 0;
int m_pnew = 0, m_pdel = 0, m_pval = 0;

struct MemberObj {
  int x = 2;
  MemberObj(bool fail = false) { if (fail) throw 1; }
  ~MemberObj();

  template <class T>
  static void *operator new(std::type_identity<T>, std::size_t n, std::align_val_t);
  template <class T>
  static void operator delete(std::type_identity<T>, void *p, std::size_t, std::align_val_t);
  template <class T>
  static void *operator new[](std::type_identity<T>, std::size_t n, std::align_val_t);
  template <class T>
  static void operator delete[](std::type_identity<T>, void *p, std::size_t, std::align_val_t);
  template <class T>
  static void *operator new(std::type_identity<T>, std::size_t n, std::align_val_t, int k);
  template <class T>
  static void operator delete(std::type_identity<T>, void *p, std::size_t, std::align_val_t, int k);
};
MemberObj::~MemberObj() {}

template <class T>
void *MemberObj::operator new(std::type_identity<T>, std::size_t n, std::align_val_t) {
  ++m_new;
  return std::malloc(n);
}
template <class T>
void MemberObj::operator delete(std::type_identity<T>, void *p, std::size_t, std::align_val_t) {
  ++m_del;
  std::free(p);
}
template <class T>
void *MemberObj::operator new[](std::type_identity<T>, std::size_t n, std::align_val_t) {
  ++m_anew;
  return std::malloc(n);
}
template <class T>
void MemberObj::operator delete[](std::type_identity<T>, void *p, std::size_t, std::align_val_t) {
  ++m_adel;
  std::free(p);
}
template <class T>
void *MemberObj::operator new(std::type_identity<T>, std::size_t n, std::align_val_t, int k) {
  ++m_pnew;
  m_pval = k;
  return std::malloc(n);
}
template <class T>
void MemberObj::operator delete(std::type_identity<T>, void *p, std::size_t, std::align_val_t, int k) {
  ++m_pdel;
  m_pval = k;
  std::free(p);
}

int main() {
  GlobalObj *g = new GlobalObj(false);
  delete g;
  try { new GlobalObj(true); } catch (int) {}
  std::printf("global %d %d\n", g_new, g_del);

  GlobalObj *ga = new GlobalObj[2];
  delete[] ga;
  try { new GlobalObj[2]{ GlobalObj(true), GlobalObj(false) }; } catch (int) {}
  std::printf("global_arr %d %d\n", g_anew, g_adel);

  try { new (7) GlobalObj(true); } catch (int) {}
  std::printf("global_place %d %d %d\n", g_pnew, g_pdel, g_pval);

  MemberObj *m = new MemberObj(false);
  delete m;
  try { new MemberObj(true); } catch (int) {}
  std::printf("member %d %d\n", m_new, m_del);

  MemberObj *ma = new MemberObj[2];
  delete[] ma;
  try { new MemberObj[2]{ MemberObj(true), MemberObj(false) }; } catch (int) {}
  std::printf("member_arr %d %d\n", m_anew, m_adel);

  try { new (9) MemberObj(true); } catch (int) {}
  std::printf("member_place %d %d %d\n", m_pnew, m_pdel, m_pval);
}
