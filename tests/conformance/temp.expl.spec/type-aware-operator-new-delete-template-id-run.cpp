// [temp.expl.spec], [temp.explicit], [basic.stc.dynamic], [expr.new],
// [expr.delete]: explicit instantiations and explicit specializations of P2719
// type-aware (`std::type_identity<T>`) `operator new`, `operator new[]`,
// `operator delete`, and `operator delete[]` function templates named with a
// template-id, at both global and class scope (WP-4876).
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
//@ args: -Wno-ext-cxx-type-aware-allocators
//@ strict-diags
//@ stdout: global_inst 1 1 1 1
//@ stdout: global_spec 10 10 10 10
//@ stdout: class_inst 1 1 1 1
//@ stdout: class_spec 10 10 10 10
#include <cstddef>
#include <cstdio>
#include <cstdlib>
#include <new>
#include <type_traits>

static int g_inst_n = 0, g_inst_d = 0, g_inst_an = 0, g_inst_ad = 0;
static int g_spec_n = 0, g_spec_d = 0, g_spec_an = 0, g_spec_ad = 0;
static int g_cls_inst_n = 0, g_cls_inst_d = 0, g_cls_inst_an = 0, g_cls_inst_ad = 0;
static int g_cls_spec_n = 0, g_cls_spec_d = 0, g_cls_spec_an = 0, g_cls_spec_ad = 0;

struct GlobalInstObj {
  int v = 1;
};
struct GlobalSpecObj {
  int v = 2;
};

template <class T>
void* operator new(std::type_identity<T>, std::size_t sz, std::align_val_t) {
  ++g_inst_n;
  return std::malloc(sz ? sz : 1);
}
template <class T>
void* operator new[](std::type_identity<T>, std::size_t sz, std::align_val_t) {
  ++g_inst_an;
  return std::malloc(sz ? sz : 1);
}
template <class T>
void operator delete(std::type_identity<T>, void* p, std::size_t,
                     std::align_val_t) noexcept {
  ++g_inst_d;
  std::free(p);
}
template <class T>
void operator delete[](std::type_identity<T>, void* p, std::size_t,
                       std::align_val_t) noexcept {
  ++g_inst_ad;
  std::free(p);
}

template void* operator new<GlobalInstObj>(std::type_identity<GlobalInstObj>,
                                           std::size_t, std::align_val_t);
template void* operator new[]<GlobalInstObj>(std::type_identity<GlobalInstObj>,
                                             std::size_t, std::align_val_t);
template void operator delete<GlobalInstObj>(std::type_identity<GlobalInstObj>,
                                             void*, std::size_t,
                                             std::align_val_t) noexcept;
template void operator delete[]<GlobalInstObj>(
    std::type_identity<GlobalInstObj>, void*, std::size_t,
    std::align_val_t) noexcept;

template <>
void* operator new<GlobalSpecObj>(std::type_identity<GlobalSpecObj>,
                                  std::size_t sz, std::align_val_t) {
  g_spec_n += 10;
  return std::malloc(sz ? sz : 1);
}
template <>
void* operator new[]<GlobalSpecObj>(std::type_identity<GlobalSpecObj>,
                                    std::size_t sz, std::align_val_t) {
  g_spec_an += 10;
  return std::malloc(sz ? sz : 1);
}
template <>
void operator delete<GlobalSpecObj>(std::type_identity<GlobalSpecObj>, void* p,
                                    std::size_t, std::align_val_t) noexcept {
  g_spec_d += 10;
  std::free(p);
}
template <>
void operator delete[]<GlobalSpecObj>(std::type_identity<GlobalSpecObj>,
                                      void* p, std::size_t,
                                      std::align_val_t) noexcept {
  g_spec_ad += 10;
  std::free(p);
}

struct TypeAwareBase {
  int x = 0;

  template <class T>
  static void* operator new(std::type_identity<T>, std::size_t sz,
                            std::align_val_t) {
    ++g_cls_inst_n;
    return std::malloc(sz ? sz : 1);
  }
  template <class T>
  static void* operator new[](std::type_identity<T>, std::size_t sz,
                              std::align_val_t) {
    ++g_cls_inst_an;
    return std::malloc(sz ? sz : 1);
  }
  template <class T>
  static void operator delete(std::type_identity<T>, void* p, std::size_t,
                              std::align_val_t) noexcept {
    ++g_cls_inst_d;
    std::free(p);
  }
  template <class T>
  static void operator delete[](std::type_identity<T>, void* p, std::size_t,
                                std::align_val_t) noexcept {
    ++g_cls_inst_ad;
    std::free(p);
  }
};

struct ClassInstObj : TypeAwareBase {};
struct ClassSpecObj : TypeAwareBase {};

template void* TypeAwareBase::operator new<ClassInstObj>(
    std::type_identity<ClassInstObj>, std::size_t, std::align_val_t);
template void* TypeAwareBase::operator new[]<ClassInstObj>(
    std::type_identity<ClassInstObj>, std::size_t, std::align_val_t);
template void TypeAwareBase::operator delete<ClassInstObj>(
    std::type_identity<ClassInstObj>, void*, std::size_t,
    std::align_val_t) noexcept;
template void TypeAwareBase::operator delete[]<ClassInstObj>(
    std::type_identity<ClassInstObj>, void*, std::size_t,
    std::align_val_t) noexcept;

template <>
void* TypeAwareBase::operator new<ClassSpecObj>(
    std::type_identity<ClassSpecObj>, std::size_t sz, std::align_val_t) {
  g_cls_spec_n += 10;
  return std::malloc(sz ? sz : 1);
}
template <>
void* TypeAwareBase::operator new[]<ClassSpecObj>(
    std::type_identity<ClassSpecObj>, std::size_t sz, std::align_val_t) {
  g_cls_spec_an += 10;
  return std::malloc(sz ? sz : 1);
}
template <>
void TypeAwareBase::operator delete<ClassSpecObj>(
    std::type_identity<ClassSpecObj>, void* p, std::size_t,
    std::align_val_t) noexcept {
  g_cls_spec_d += 10;
  std::free(p);
}
template <>
void TypeAwareBase::operator delete[]<ClassSpecObj>(
    std::type_identity<ClassSpecObj>, void* p, std::size_t,
    std::align_val_t) noexcept {
  g_cls_spec_ad += 10;
  std::free(p);
}

int main() {
  GlobalInstObj* gi = new GlobalInstObj();
  delete gi;
  GlobalInstObj* gia = new GlobalInstObj[2];
  delete[] gia;
  std::printf("global_inst %d %d %d %d\n", g_inst_n, g_inst_d, g_inst_an,
              g_inst_ad);

  GlobalSpecObj* gs = new GlobalSpecObj();
  delete gs;
  GlobalSpecObj* gsa = new GlobalSpecObj[2];
  delete[] gsa;
  std::printf("global_spec %d %d %d %d\n", g_spec_n, g_spec_d, g_spec_an,
              g_spec_ad);

  ClassInstObj* ci = new ClassInstObj();
  delete ci;
  ClassInstObj* cia = new ClassInstObj[2];
  delete[] cia;
  std::printf("class_inst %d %d %d %d\n", g_cls_inst_n, g_cls_inst_d,
              g_cls_inst_an, g_cls_inst_ad);

  ClassSpecObj* cs = new ClassSpecObj();
  delete cs;
  ClassSpecObj* csa = new ClassSpecObj[2];
  delete[] csa;
  std::printf("class_spec %d %d %d %d\n", g_cls_spec_n, g_cls_spec_d,
              g_cls_spec_an, g_cls_spec_ad);
  return 0;
}
