// [expr.delete]/10, [basic.stc.dynamic.deallocation], [over.match.best],
// [temp.func.order] (P2719, WP-4853): non-tied type-aware `operator delete` /
// `operator delete[]` overload resolution selects the uniquely best candidate
// regardless of declaration order (more specialized template, more constrained
// template, non-template over template, redeclared template), in both global
// and class scope, matching clang 22 IR.
//@ expect: ir
//@ min-oracle: 22
//@ requires: clang>=22
//@ args: -std=c++26 -Wno-ext-cxx-type-aware-allocators

namespace std {
  using size_t = __SIZE_TYPE__;
  enum class align_val_t : size_t {};
  template <class T> struct type_identity { using type = T; };
}

template <class T> concept Small = sizeof(T) >= 1;
template <class T> concept SmallAndInt = Small<T> && sizeof(T) >= sizeof(int);

template <class T> struct BoxA { int x; };
template <class T> struct BoxB { int x; };
struct Exact { int x; };
struct Constrained { int x; };
struct Plain { int x; };

// Redeclared global type-aware template (without, then with `noexcept`).
template <class T>
void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t);
template <class T>
void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept;

// More specialized global template declared AFTER `T` (order A then B).
template <class T>
void operator delete(std::type_identity<BoxA<T>>, void *, std::size_t, std::align_val_t) noexcept;

// More specialized global array template declared BEFORE `T` (order B then A).
template <class T>
void operator delete[](std::type_identity<BoxB<T>>, void *, std::size_t, std::align_val_t) noexcept;
template <class T>
void operator delete[](std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept;

// Non-template beats template.
void operator delete(std::type_identity<Exact>, void *, std::size_t, std::align_val_t) noexcept;

// More constrained template beats less constrained template.
template <Small T>
void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept;
template <SmallAndInt T>
void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept;

// Class-scope more-specialized in order A then B.
template <class T> struct ClassSpecAB {
  int x;
  template <class U> void *operator new(std::type_identity<U>, std::size_t, std::align_val_t);
  template <class U> void operator delete(std::type_identity<U>, void *, std::size_t, std::align_val_t) noexcept;
  template <class U> void operator delete(std::type_identity<ClassSpecAB<U>>, void *, std::size_t, std::align_val_t) noexcept;
};

// Class-scope more-specialized in order B then A.
template <class T> struct ClassSpecBA {
  int x;
  template <class U> void *operator new(std::type_identity<U>, std::size_t, std::align_val_t);
  template <class U> void operator delete(std::type_identity<ClassSpecBA<U>>, void *, std::size_t, std::align_val_t) noexcept;
  template <class U> void operator delete(std::type_identity<U>, void *, std::size_t, std::align_val_t) noexcept;
};

// Class-scope more-constrained in order A then B.
struct ClassConstrAB {
  int x;
  template <class U> void *operator new(std::type_identity<U>, std::size_t, std::align_val_t);
  template <Small U> void operator delete(std::type_identity<U>, void *, std::size_t, std::align_val_t) noexcept;
  template <SmallAndInt U> void operator delete(std::type_identity<U>, void *, std::size_t, std::align_val_t) noexcept;
};

// Class-scope more-constrained in order B then A.
struct ClassConstrBA {
  int x;
  template <class U> void *operator new(std::type_identity<U>, std::size_t, std::align_val_t);
  template <SmallAndInt U> void operator delete(std::type_identity<U>, void *, std::size_t, std::align_val_t) noexcept;
  template <Small U> void operator delete(std::type_identity<U>, void *, std::size_t, std::align_val_t) noexcept;
};

void del_box_a(BoxA<int> *p) { delete p; }
void del_box_b_arr(BoxB<int> *p) { delete[] p; }
void del_exact(Exact *p) { delete p; }
void del_constrained(Constrained *p) { delete p; }
void del_plain_arr(Plain *p) { delete[] p; }
void del_cls_spec_ab(ClassSpecAB<int> *p) { delete p; }
void del_cls_spec_ba(ClassSpecBA<int> *p) { delete p; }
void del_cls_constr_ab(ClassConstrAB *p) { delete p; }
void del_cls_constr_ba(ClassConstrBA *p) { delete p; }
