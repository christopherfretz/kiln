// [temp.alias], Itanium ABI substitutions (WP-4238): an instantiation-dependent
// non-dependent alias template specialization (`first<A, typename T::X>`) skips
// canonicalization in `mangleType` and peels top-level sugar, keying its
// substitution by the peeled node. Under `-fclang-compat=22` alias arguments
// stay sugared (`ParenType` on `void(*)()`/`void(S::*)()`, `Elaborated` on `S*`
// and `T S::*`, `Typedef` on `Int*`), so `za(first<void(S::*)(), typename T::X>,
// void(S::*)())` mangles `M1SFvvEMS1_FvvE`; under `-fclang-compat=19` alias
// arguments are canonicalized at substitution, giving `M1SFvvES3_` while
// non-argument sugared alias bodies (`always_mptr<T::X>`) still give
// `M1SFvvEMS1_FvvE` in both modes.
//@ expect: ir

struct S {};
struct T2 {};
using S_alias = S;
using Int = int;
using Arr = int[3];
using Fn = void();
using CFn = void() const;
using MemFn = void (S::*)();
using MemData = int S::*;

template <typename A, typename B> using first = A;
template <typename A, typename B> using first2 = A;
template <typename A> using id = A;
template <typename B> using always_mptr = void (S::*)();
template <typename B> using always_sptr = S *;
template <typename B> using always_iptr = Int *;
template <typename B> using always_fnptr = void (*)();
template <typename B> using always_mdata = int S::*;

template <typename U> struct Box {};
template <typename A, typename B = int> struct Two {};
template <typename A, typename B = int, typename C = double> struct Three {};
namespace Ns {
template <typename A, typename B = int> struct Two {};
}
template <typename A, typename B> using outer = first<A, B>;
struct HasXY {
  using X = int;
  using Y = int;
};

template <typename T>
void za(first<void (S::*)(), typename T::X>, void (S::*)()) {}
template <typename T>
void za_fnptr(first<void (*)(), typename T::X>, void (*)()) {}
template <typename T> void za_iptr(first<int *, typename T::X>, int *) {}
template <typename T> void za_sptr(first<S *, typename T::X>, S *) {}
template <typename T>
void za_nondep(first<void (S::*)(), int>, void (S::*)()) {}
template <typename T>
void za_same_alias(first<void (S::*)(), typename T::X>,
                   first<void (S::*)(), typename T::X>) {}
template <typename T>
void za_other_alias(first<void (S::*)(), typename T::X>,
                    first2<void (S::*)(), typename T::X>) {}
template <typename T>
void za_three(first<void (S::*)(), typename T::X>, void (S::*)(),
              void (S::*)()) {}
template <typename T>
void za_rev(void (S::*)(), first<void (S::*)(), typename T::X>) {}
template <typename T>
void za_mdata(first<int S::*, typename T::X>, int S::*) {}
template <typename T>
void za_fn_sub(first<void (S::*)(), typename T::X>, void (*)()) {}
template <typename T>
void za_fn_sub_rev(void (*)(), first<void (S::*)(), typename T::X>) {}
template <typename T>
void za_nested1(first<id<void (S::*)()>, typename T::X>, void (S::*)()) {}
template <typename T>
void za_nested2(id<first<void (S::*)(), typename T::X>>, void (S::*)()) {}
template <typename T>
void za_dep(first<void (T::*)(), typename T::X>, void (T::*)()) {}
template <typename T>
void za_const_sptr(first<const S *, typename T::X>, const S *) {}
template <typename T>
void za_top_const(first<S *const, typename T::X>, S *const) {}
template <typename T>
void za_typedef_iptr(first<Int *, typename T::X>, int *) {}
template <typename T>
void za_typedef_same(first<Int *, typename T::X>, first<Int *, typename T::X>) {
}
template <typename T>
void za_arr_ptr(first<int (*)[3], typename T::X>, int (*)[3]) {}
template <typename T>
void za_box_ptr(first<Box<int> *, typename T::X>, Box<int> *) {}
template <typename T>
void za_box_val(first<Box<int>, typename T::X>, Box<int>) {}
template <typename T>
void za_mptr_const(first<void (S::*)() const, typename T::X>,
                   void (S::*)() const) {}
template <typename T>
void za_mptr_const_box(first<void (S::*)() const, typename T::X>,
                       Box<void() const>) {}
template <typename T>
void za_mptr_ref(first<void (S::*)() &, typename T::X>, void (S::*)() &) {}
template <typename T>
void za_mptr_ne(first<void (S::*)() noexcept, typename T::X>,
                void (S::*)() noexcept) {}
template <typename T>
void za_mptr_diff_sugar(first<void (S::*)(), typename T::X>,
                        first<Fn S::*, typename T::X>) {}
template <typename T>
void za_mptr_ptr(first<void (S::*)(), typename T::X> *, void (S::**)()) {}
template <typename T>
void za_mptr_const_ptr(const first<void (S::*)(), typename T::X> *,
                       void (S::*const *)()) {}
template <typename T>
void za_mptr_box(Box<first<void (S::*)(), typename T::X>>, Box<void (S::*)()>) {
}
template <typename T>
void za_always_mptr(always_mptr<typename T::X>, void (S::*)()) {}
template <typename T> void za_always_sptr(always_sptr<typename T::X>, S *) {}
template <typename T> void za_always_iptr(always_iptr<typename T::X>, int *) {}
template <typename T>
void za_always_fnptr(always_fnptr<typename T::X>, void (*)()) {}
template <typename T>
void za_always_mdata(always_mdata<typename T::X>, int S::*) {}
void canon_mptr_fn(void (S::*)(), void (*)(), void (*)()) {}
void canon_mptr_two(void (S::*)(), void (T2::*)(), int *, int *) {}
void canon_mptr_box(void (S::*)(), Box<void()>) {}
void canon_box_mptr(Box<void()>, void (S::*)()) {}

// Written class-template arguments with defaults inside an instantiation-
// dependent alias (MED-2): compat 22 stops at the non-alias
// TemplateSpecialization and mangles written args (`3TwoIcES2_`), while
// compat 19 canonicalizes alias args (`3TwoIciES2_`).
template <typename T> void ze(first<Two<char>, typename T::X>, Two<char>) {}
template <typename T>
void ze_multi(first<Three<char>, typename T::X>, Three<char>) {}
template <typename T>
void ze_nested(outer<Two<char>, typename T::X>, Two<char>) {}
template <typename T>
void ze_top_const(first<const Two<char>, typename T::X>, Two<char>) {}
template <typename T>
void ze_cref(first<const Two<char> &, typename T::X>, const Two<char> &) {}
template <typename T>
void ze_const_outer(const first<Two<char>, typename T::X> &,
                    const Two<char> &) {}
template <typename T>
void ze_ptr(first<Two<char> *, typename T::X>, Two<char> *) {}
template <typename T>
void ze_ns(first<Ns::Two<char>, typename T::X>, Ns::Two<char>, Ns::Two<int>) {}

// Redeclared function templates with different alias sugar (MED-4): mangle
// the most recent declaration visible at the point of specialization.
template <typename T>
void z_redecl1(first<void (S::*)(), typename T::X>, void (S::*)());
template <typename T> void z_redecl1(void (S::*)(), void (S::*)()) {}

template <typename T> void z_redecl2(void (S::*)(), void (S::*)());
template <typename T>
void z_redecl2(first<void (S::*)(), typename T::X>, void (S::*)()) {}

void use() {
  za<HasXY>(nullptr, nullptr);
  za_fnptr<HasXY>(nullptr, nullptr);
  za_iptr<HasXY>(nullptr, nullptr);
  za_sptr<HasXY>(nullptr, nullptr);
  za_nondep<HasXY>(nullptr, nullptr);
  za_same_alias<HasXY>(nullptr, nullptr);
  za_other_alias<HasXY>(nullptr, nullptr);
  za_three<HasXY>(nullptr, nullptr, nullptr);
  za_rev<HasXY>(nullptr, nullptr);
  za_mdata<HasXY>(nullptr, nullptr);
  za_fn_sub<HasXY>(nullptr, nullptr);
  za_fn_sub_rev<HasXY>(nullptr, nullptr);
  za_nested1<HasXY>(nullptr, nullptr);
  za_nested2<HasXY>(nullptr, nullptr);
  za_dep<HasXY>(nullptr, nullptr);
  za_const_sptr<HasXY>(nullptr, nullptr);
  za_top_const<HasXY>(nullptr, nullptr);
  za_typedef_iptr<HasXY>(nullptr, nullptr);
  za_typedef_same<HasXY>(nullptr, nullptr);
  za_arr_ptr<HasXY>(nullptr, nullptr);
  za_box_ptr<HasXY>(nullptr, nullptr);
  za_box_val<HasXY>({}, {});
  za_mptr_const<HasXY>(nullptr, nullptr);
  za_mptr_const_box<HasXY>(nullptr, {});
  za_mptr_ref<HasXY>(nullptr, nullptr);
  za_mptr_ne<HasXY>(nullptr, nullptr);
  za_mptr_diff_sugar<HasXY>(nullptr, nullptr);
  za_mptr_ptr<HasXY>(nullptr, nullptr);
  za_mptr_const_ptr<HasXY>(nullptr, nullptr);
  za_mptr_box<HasXY>({}, {});
  za_always_mptr<HasXY>(nullptr, nullptr);
  za_always_sptr<HasXY>(nullptr, nullptr);
  za_always_iptr<HasXY>(nullptr, nullptr);
  za_always_fnptr<HasXY>(nullptr, nullptr);
  za_always_mdata<HasXY>(nullptr, nullptr);
  canon_mptr_fn(nullptr, nullptr, nullptr);
  canon_mptr_two(nullptr, nullptr, nullptr, nullptr);
  canon_mptr_box(nullptr, {});
  canon_box_mptr({}, nullptr);
  ze<HasXY>({}, {});
  ze_multi<HasXY>({}, {});
  ze_nested<HasXY>({}, {});
  ze_top_const<HasXY>({}, {});
  ze_cref<HasXY>({}, {});
  ze_const_outer<HasXY>({}, {});
  ze_ptr<HasXY>(nullptr, nullptr);
  ze_ns<HasXY>({}, {}, {});
  z_redecl1<HasXY>(nullptr, nullptr);
  z_redecl2<HasXY>(nullptr, nullptr);
}
