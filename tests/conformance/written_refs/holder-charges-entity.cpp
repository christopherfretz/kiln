// A charge follows its holder, never its place (spec/ast.md §18.14.11,
// WP-5107): entity homes. A partial selection made while a class or
// variable template specialization is formed is placed in that entity,
// which never closes as a key; the entity's extent takes it into its bit
// (rule K) and the consumer reads the bit (rule O). Static member function,
// member function, member function template, typedef, base, field, nested
// class and variable, each also reached through a function call. The
// static data member, default argument and exception specification forms,
// read directly and through a call, are on-demand parts: charged in the
// clean twin too (a known limit, WP-5105).
// The size twins replace `sizeof(int)` in `W` by `sizeof(long)`, which flips
// `D6`'s unrecorded base (a `noexcept` read) and with it every value below
// (`want`); the clean twin replaces `using Hold = D6;` by `D6C`, a fully
// keyed class. `PS<T, Tag>` (one specialization per case, by its tag)
// selects its partial specialization through the concept `Cw`, whose check
// reads `Hold`: in the size twins that selection is charged, so every
// consumer key below is charged in both (its value flips with the twin) and
// certified in the clean twin, at compat 19 and 22. The Rust tests
// `holder_charges_*` (crates/kiln_parse/tests/written_refs.rs) run the
// three twins and name the keys.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: holder-charges-entity.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct Meta {};
struct Other {};
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
struct D6 : Pick<noexcept(W<long>()), Meta, Other>::type {};
struct D6C : Pick<__is_same(long, long), Meta, Other>::type {};
using Hold = D6;
template <class U> struct Wrap { using type = Hold; };
template <class U> concept Cw = __is_base_of(Meta, typename U::type);
constexpr int want = __is_base_of(Meta, Hold) ? 1 : 2;
template <class T, class Tag, class = void> struct PS { static constexpr int value = 2; };
template <class T, class Tag> struct PS<T, Tag, typename EI<Cw<Wrap<T>>, void>::type> {
  static constexpr int value = 1;
};

// f4_fn_decl: a static member function's declared return type.
struct f4_fn_decl;
template <class T> struct f4_fn_decl_B { static auto get() -> IC<int, PS<T, f4_fn_decl>::value>; };
template <class T> using f4_fn_decl_A = IC<int, decltype(f4_fn_decl_B<T>::get())::value + 0>;
static_assert(f4_fn_decl_A<int>::value == want);

// f4_fn: a non-static member function, called on an object.
struct f4_fn;
template <class T> struct f4_fn_B { auto get() -> IC<int, PS<T, f4_fn>::value>; };
template <class T> using f4_fn_A = IC<int, decltype(f4_fn_B<T>().get())::value + 0>;
static_assert(f4_fn_A<int>::value == want);

// f4_memtmpl: a member function template.
struct f4_memtmpl;
template <class T> struct f4_memtmpl_B {
  template <class U> static auto get(U) -> IC<int, PS<T, f4_memtmpl>::value>;
};
template <class T> using f4_memtmpl_A = IC<int, decltype(f4_memtmpl_B<T>::get(0))::value + 0>;
static_assert(f4_memtmpl_A<int>::value == want);

// f4_typedef: a member typedef.
struct f4_typedef;
template <class T> struct f4_typedef_B { using type = IC<int, PS<T, f4_typedef>::value>; };
template <class T> using f4_typedef_A = IC<int, f4_typedef_B<T>::type::value + 0>;
static_assert(f4_typedef_A<int>::value == want);

// f4_base: a base class.
struct f4_base;
template <class T> struct f4_base_B : IC<int, PS<T, f4_base>::value> {};
template <class T> using f4_base_A = IC<int, f4_base_B<T>::value + 0>;
static_assert(f4_base_A<int>::value == want);

// f4_field: a non-static data member's type.
struct f4_field;
template <class T> struct f4_field_B { IC<int, PS<T, f4_field>::value> f; };
template <class T> using f4_field_A = IC<int, decltype(f4_field_B<T>::f)::value + 0>;
static_assert(f4_field_A<int>::value == want);

// f4_nested: a nested class's member typedef.
struct f4_nested;
template <class T> struct f4_nested_B {
  struct In { using type = IC<int, PS<T, f4_nested>::value>; };
};
template <class T> using f4_nested_A = IC<int, f4_nested_B<T>::In::type::value + 0>;
static_assert(f4_nested_A<int>::value == want);

// f4_var: a variable template's declared type.
struct f4_var;
template <class T> IC<int, PS<T, f4_var>::value> f4_var_v;
template <class T> using f4_var_A = IC<int, decltype(f4_var_v<T>)::value + 0>;
static_assert(f4_var_A<int>::value == want);

// f4_static: a static data member's initializer (an on-demand part).
struct f4_static;
template <class T> struct f4_static_B { static constexpr int v = PS<T, f4_static>::value; };
template <class T> using f4_static_A = IC<int, f4_static_B<T>::v + 0>;
static_assert(f4_static_A<int>::value == want);

// f4_defarg: a default function argument (an on-demand part).
struct f4_defarg;
template <class T> struct f4_defarg_B {
  static constexpr int get(int x = PS<T, f4_defarg>::value) { return x; }
};
template <class T> using f4_defarg_A = IC<int, f4_defarg_B<T>::get() + 0>;
static_assert(f4_defarg_A<int>::value == want);

// f4_excspec: an exception specification (an on-demand part).
struct f4_excspec;
template <class T> struct f4_excspec_B { static void get() noexcept(PS<T, f4_excspec>::value == 1); };
template <class T> using f4_excspec_A = IC<int, noexcept(f4_excspec_B<T>::get()) ? 1 : 2>;
static_assert(f4_excspec_A<int>::value == want);

// The call forms: the member is reached through a function template's
// successful deduction.
struct f4_fn_decl_call;
template <class T> struct f4_fn_decl_call_B {
  static auto get() -> IC<int, PS<T, f4_fn_decl_call>::value>;
};
template <class T> auto f4_fn_decl_call_g(T) -> decltype(f4_fn_decl_call_B<T>::get());
template <class T> using f4_fn_decl_call_A = IC<int, decltype(f4_fn_decl_call_g(T()))::value + 0>;
static_assert(f4_fn_decl_call_A<int>::value == want);

struct f4_typedef_call;
template <class T> struct f4_typedef_call_B { using type = IC<int, PS<T, f4_typedef_call>::value>; };
template <class T> typename f4_typedef_call_B<T>::type f4_typedef_call_g(T);
template <class T> using f4_typedef_call_A = IC<int, decltype(f4_typedef_call_g(T()))::value + 0>;
static_assert(f4_typedef_call_A<int>::value == want);

struct f4_base_call;
template <class T> struct f4_base_call_B : IC<int, PS<T, f4_base_call>::value> {};
template <class T> f4_base_call_B<T> f4_base_call_g(T);
template <class T> using f4_base_call_A = IC<int, decltype(f4_base_call_g(T()))::value + 0>;
static_assert(f4_base_call_A<int>::value == want);

struct f4_field_call;
template <class T> struct f4_field_call_B { IC<int, PS<T, f4_field_call>::value> f; };
template <class T> auto f4_field_call_g(T) -> decltype(f4_field_call_B<T>::f);
template <class T> using f4_field_call_A = IC<int, decltype(f4_field_call_g(T()))::value + 0>;
static_assert(f4_field_call_A<int>::value == want);

struct f4_nested_call;
template <class T> struct f4_nested_call_B {
  struct In { using type = IC<int, PS<T, f4_nested_call>::value>; };
};
template <class T> typename f4_nested_call_B<T>::In::type f4_nested_call_g(T);
template <class T> using f4_nested_call_A = IC<int, decltype(f4_nested_call_g(T()))::value + 0>;
static_assert(f4_nested_call_A<int>::value == want);

struct f4_var_call;
template <class T> IC<int, PS<T, f4_var_call>::value> f4_var_call_v;
template <class T> auto f4_var_call_g(T) -> decltype(f4_var_call_v<T>);
template <class T> using f4_var_call_A = IC<int, decltype(f4_var_call_g(T()))::value + 0>;
static_assert(f4_var_call_A<int>::value == want);

struct f4_fn_call;
template <class T> struct f4_fn_call_B { auto get() -> IC<int, PS<T, f4_fn_call>::value>; };
template <class T> auto f4_fn_call_g(T) -> decltype(f4_fn_call_B<T>().get());
template <class T> using f4_fn_call_A = IC<int, decltype(f4_fn_call_g(T()))::value + 0>;
static_assert(f4_fn_call_A<int>::value == want);

struct f4_memtmpl_call;
template <class T> struct f4_memtmpl_call_B {
  template <class U> static auto get(U) -> IC<int, PS<T, f4_memtmpl_call>::value>;
};
template <class T> auto f4_memtmpl_call_g(T t) -> decltype(f4_memtmpl_call_B<T>::get(t));
template <class T> using f4_memtmpl_call_A = IC<int, decltype(f4_memtmpl_call_g(T()))::value + 0>;
static_assert(f4_memtmpl_call_A<int>::value == want);

struct f4_static_call;
template <class T> struct f4_static_call_B { static constexpr int v = PS<T, f4_static_call>::value; };
template <class T> auto f4_static_call_g(T) -> IC<int, f4_static_call_B<T>::v>;
template <class T> using f4_static_call_A = IC<int, decltype(f4_static_call_g(T()))::value + 0>;
static_assert(f4_static_call_A<int>::value == want);

struct f4_defarg_call;
template <class T> struct f4_defarg_call_B {
  static constexpr int get(int x = PS<T, f4_defarg_call>::value) { return x; }
};
template <class T> auto f4_defarg_call_g(T) -> IC<int, f4_defarg_call_B<T>::get()>;
template <class T> using f4_defarg_call_A = IC<int, decltype(f4_defarg_call_g(T()))::value + 0>;
static_assert(f4_defarg_call_A<int>::value == want);

struct f4_excspec_call;
template <class T> struct f4_excspec_call_B { static void get() noexcept(PS<T, f4_excspec_call>::value == 1); };
template <class T> auto f4_excspec_call_g(T) -> IC<int, noexcept(f4_excspec_call_B<T>::get()) ? 1 : 2>;
template <class T> using f4_excspec_call_A = IC<int, decltype(f4_excspec_call_g(T()))::value + 0>;
static_assert(f4_excspec_call_A<int>::value == want);
