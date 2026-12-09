// [expr.new], [expr.delete], [basic.stc.dynamic.deallocation]: type-aware
// (`std::type_identity<T>`) global `operator new` and `operator delete`
// declarations (single, array, placement, and template) redeclared across
// block-scope and friend declarations denote a single entity and must be
// deduplicated in `resolve_usual_dealloc`, `find_operator_new_template`, and
// `matching_operator_delete` rather than failing with ambiguity or skipping
// cleanup (WP-4852).
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
//@ args: -Wno-ext-cxx-type-aware-allocators
//@ strict-diags
//@ stdout: usual 1 1
//@ stdout: cleanup 1 1
//@ stdout: array 1 1
//@ stdout: place 1 1 7
//@ stdout: tmpl 1 1
#include <cstddef>
#include <cstdio>
#include <cstdlib>
#include <new>
#include <type_traits>

int g_usual_new = 0, g_usual_del = 0;
int g_clean_new = 0, g_clean_del = 0;
int g_arr_new = 0, g_arr_del = 0;
int g_place_new = 0, g_place_del = 0, g_place_val = 0;
int g_tmpl_new = 0, g_tmpl_del = 0;

struct UsualObj {
  int x;
};
struct CleanObj {
  CleanObj() { throw 1; }
};
struct ArrObj {
  int v = 1;
};
struct PlaceTag {
  int v;
};
struct PlaceObj {
  PlaceObj() { throw 1; }
};

void* operator new(std::type_identity<UsualObj>, std::size_t sz, std::align_val_t);
void operator delete(std::type_identity<UsualObj>, void* p, std::size_t, std::align_val_t) noexcept;

void* operator new(std::type_identity<CleanObj>, std::size_t sz, std::align_val_t);
void operator delete(std::type_identity<CleanObj>, void* p, std::size_t, std::align_val_t) noexcept;

void* operator new[](std::type_identity<ArrObj>, std::size_t sz, std::align_val_t);
void operator delete[](std::type_identity<ArrObj>, void* p, std::size_t,
                       std::align_val_t) noexcept;

void* operator new(std::type_identity<PlaceObj>, std::size_t sz, std::align_val_t, PlaceTag t);
void operator delete(std::type_identity<PlaceObj>, void* p, std::size_t, std::align_val_t,
                     PlaceTag t) noexcept;

void redecl_in_block() {
  void* operator new(std::type_identity<UsualObj>, std::size_t sz, std::align_val_t);
  void operator delete(std::type_identity<UsualObj>, void* p, std::size_t,
                       std::align_val_t) noexcept;

  void* operator new(std::type_identity<CleanObj>, std::size_t sz, std::align_val_t);
  void operator delete(std::type_identity<CleanObj>, void* p, std::size_t,
                       std::align_val_t) noexcept;

  void* operator new[](std::type_identity<ArrObj>, std::size_t sz, std::align_val_t);
  void operator delete[](std::type_identity<ArrObj>, void* p, std::size_t,
                         std::align_val_t) noexcept;

  void* operator new(std::type_identity<PlaceObj>, std::size_t sz, std::align_val_t, PlaceTag t);
  void operator delete(std::type_identity<PlaceObj>, void* p, std::size_t, std::align_val_t,
                       PlaceTag t) noexcept;
}

void* operator new(std::type_identity<UsualObj>, std::size_t sz, std::align_val_t) {
  ++g_usual_new;
  return std::malloc(sz ? sz : 1);
}
void operator delete(std::type_identity<UsualObj>, void* p, std::size_t,
                     std::align_val_t) noexcept {
  ++g_usual_del;
  std::free(p);
}

void* operator new(std::type_identity<CleanObj>, std::size_t sz, std::align_val_t) {
  ++g_clean_new;
  return std::malloc(sz ? sz : 1);
}
void operator delete(std::type_identity<CleanObj>, void* p, std::size_t,
                     std::align_val_t) noexcept {
  ++g_clean_del;
  std::free(p);
}

void* operator new[](std::type_identity<ArrObj>, std::size_t sz, std::align_val_t) {
  ++g_arr_new;
  return std::malloc(sz ? sz : 1);
}
void operator delete[](std::type_identity<ArrObj>, void* p, std::size_t,
                       std::align_val_t) noexcept {
  ++g_arr_del;
  std::free(p);
}

void* operator new(std::type_identity<PlaceObj>, std::size_t sz, std::align_val_t, PlaceTag t) {
  ++g_place_new;
  g_place_val = t.v;
  return std::malloc(sz ? sz : 1);
}
void operator delete(std::type_identity<PlaceObj>, void* p, std::size_t, std::align_val_t,
                     PlaceTag t) noexcept {
  ++g_place_del;
  g_place_val = t.v;
  std::free(p);
}

struct TmplObj {
  int x;
};

template <class T>
void* operator new(std::type_identity<T>, std::size_t sz, std::align_val_t);
template <class T>
void operator delete(std::type_identity<T>, void* p, std::size_t, std::align_val_t) noexcept;
struct FriendTmpl {
  template <class T>
  friend void* operator new(std::type_identity<T>, std::size_t sz, std::align_val_t);
  template <class T>
  friend void operator delete(std::type_identity<T>, void* p, std::size_t,
                              std::align_val_t) noexcept;
};
template <class T>
void* operator new(std::type_identity<T>, std::size_t sz, std::align_val_t) {
  ++g_tmpl_new;
  return std::malloc(sz ? sz : 1);
}
template <class T>
void operator delete(std::type_identity<T>, void* p, std::size_t, std::align_val_t) noexcept {
  ++g_tmpl_del;
  std::free(p);
}

int main() {
  UsualObj* u = new UsualObj{42};
  delete u;
  std::printf("usual %d %d\n", g_usual_new, g_usual_del);

  try {
    (void)new CleanObj();
  } catch (int) {
  }
  std::printf("cleanup %d %d\n", g_clean_new, g_clean_del);

  ArrObj* a = new ArrObj[2];
  delete[] a;
  std::printf("array %d %d\n", g_arr_new, g_arr_del);

  try {
    (void)new (PlaceTag{7}) PlaceObj();
  } catch (int) {
  }
  std::printf("place %d %d %d\n", g_place_new, g_place_del, g_place_val);

  TmplObj* t = new TmplObj{9};
  delete t;
  std::printf("tmpl %d %d\n", g_tmpl_new, g_tmpl_del);
}
