// The root of a failed match reads `failed` for every slot whose substitution
// trapped an error ([temp.deduct.general]/8, [temp.spec.partial.match]/2,
// spec/ast.md §18.14.10), whatever the substitution returned: a node over an
// error (a `new` with an initializer, a braced argument, a deleted
// conversion) or a complete one (an access check, narrowing, a deleted
// destructor). The slots after it stay as they are, and so does the root of
// each match that succeeds.
//@ std: c++20
//@ args: -fkiln-written-ref-keys -Wno-c99-designator -Wno-reorder-init-list
//@ written-refs: failed-attempt-root-slots.refs

template <class...> using void_t = void;
template <class T> T dv() noexcept;
template <class T> struct Ok { using type = T; };
void *operator new(decltype(sizeof 0), void *) noexcept;

struct Any { Any(void *); };
struct Two { int a; int b; };
struct NoCtor { NoCtor(void *) = delete; };
struct Ref { int &r; };
struct NoDtor { NoDtor(void *); ~NoDtor() = delete; };
class PrivDtor { ~PrivDtor(); public: PrivDtor(void *); };
struct NoBool { operator bool() const = delete; };
struct Bool { operator bool() const; };
class PrivNew { static void *operator new(decltype(sizeof 0)); public: PrivNew(void *); };
struct Pub { static int s; int m; static void f(); using type = int; };
class Prv { static int s; int m; static void f(); using type = int; };
struct Del { static void f() = delete; };

// (1) The substitution returned a node over an error.
template <class T, class = void, class = int> struct NewParen { static constexpr bool v = false; };
template <class T> struct NewParen<T, void_t<decltype((void)(new T(dv<void *>())))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(NewParen<Any>::v);
static_assert(!NewParen<int>::v);
template <class T, class = void, class = int> struct NewBrace { static constexpr bool v = false; };
template <class T> struct NewBrace<T, void_t<decltype((void)(new T{dv<void *>()}))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(NewBrace<Any>::v);
static_assert(!NewBrace<int>::v);
static_assert(!NewBrace<NoCtor>::v);
template <class T, class = void, class = int> struct NewEmpty { static constexpr bool v = false; };
template <class T> struct NewEmpty<T, void_t<decltype((void)(new T{}))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(NewEmpty<Two>::v);
static_assert(!NewEmpty<Ref>::v);
template <class T, class = void, class = int> struct NewArray { static constexpr bool v = false; };
template <class T> struct NewArray<T, void_t<decltype((void)(new T[2]{{dv<void *>()}, {dv<void *>()}}))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(NewArray<Any>::v);
static_assert(!NewArray<int>::v);
template <class T, class = void, class = int> struct NewPlace { static constexpr bool v = false; };
template <class T> struct NewPlace<T, void_t<decltype((void)(new (dv<void *>()) T(dv<void *>())))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(NewPlace<Any>::v);
static_assert(!NewPlace<int>::v);
template <class T, class = void, class = int> struct InSizeof { static constexpr bool v = false; };
template <class T> struct InSizeof<T, void_t<decltype((void)(sizeof(new T(dv<void *>()))))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(InSizeof<Any>::v);
static_assert(!InSizeof<int>::v);
template <class T, class = void, class = int> struct InNoexcept { static constexpr bool v = false; };
template <class T> struct InNoexcept<T, void_t<decltype((void)(noexcept(new T(dv<void *>()))))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(InNoexcept<Any>::v);
static_assert(!InNoexcept<int>::v);
template <class T, class = void, class = int> struct InCond { static constexpr bool v = false; };
template <class T> struct InCond<T, void_t<decltype((void)(dv<bool>() ? new T(dv<void *>()) : nullptr))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(InCond<Any>::v);
static_assert(!InCond<int>::v);
template <class T, class = void, class = int> struct ArgBrace { static constexpr bool v = false; };
template <class T> struct ArgBrace<T, void_t<decltype((void)(dv<void (*)(T)>()({dv<void *>()})))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(ArgBrace<Any>::v);
static_assert(!ArgBrace<int>::v);
static_assert(!ArgBrace<NoCtor>::v);
template <class T, class = void, class = int> struct ArgEmpty { static constexpr bool v = false; };
template <class T> struct ArgEmpty<T, void_t<decltype((void)(dv<void (*)(int, T)>()(1, {})))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(ArgEmpty<Two>::v);
static_assert(!ArgEmpty<Any>::v);
template <class T, class = void, class = int> struct Assign { static constexpr bool v = false; };
template <class T> struct Assign<T, void_t<decltype((void)(dv<T &>() = {dv<void *>()}))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(Assign<Any>::v);
static_assert(!Assign<NoCtor>::v);
template <class T, class = void, class = int> struct EmptyTemp { static constexpr bool v = false; };
template <class T> struct EmptyTemp<T, void_t<decltype((void)(T{}))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(EmptyTemp<Two>::v);
static_assert(!EmptyTemp<Ref>::v);
template <class T, class = void, class = int> struct CastDtor { static constexpr bool v = false; };
template <class T> struct CastDtor<T, void_t<decltype((void)(T(dv<void *>())))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(CastDtor<Any>::v);
static_assert(!CastDtor<NoDtor>::v);
template <class T, class = void, class = int> struct Not { static constexpr bool v = false; };
template <class T> struct Not<T, void_t<decltype((void)(!dv<T>()))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(Not<Bool>::v);
static_assert(!Not<NoBool>::v);

// (2) The substitution returned a complete node.
template <class T, class = void, class = int> struct PrivStatic { static constexpr bool v = false; };
template <class T> struct PrivStatic<T, void_t<decltype((void)(T::s))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(PrivStatic<Pub>::v);
static_assert(!PrivStatic<Prv>::v);
template <class T, class = void, class = int> struct PrivMember { static constexpr bool v = false; };
template <class T> struct PrivMember<T, void_t<decltype((void)(dv<T &>().m))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(PrivMember<Pub>::v);
static_assert(!PrivMember<Prv>::v);
template <class T, class = void, class = int> struct PrivCall { static constexpr bool v = false; };
template <class T> struct PrivCall<T, void_t<decltype((void)(T::f()))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(PrivCall<Pub>::v);
static_assert(!PrivCall<Prv>::v);
static_assert(!PrivCall<Del>::v);
template <class T, class = void, class = int> struct PrivTemp { static constexpr bool v = false; };
template <class T> struct PrivTemp<T, void_t<decltype((void)(T(dv<void *>())))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(PrivTemp<Any>::v);
static_assert(!PrivTemp<PrivDtor>::v);
template <class T, class = void, class = int> struct PrivOpNew { static constexpr bool v = false; };
template <class T> struct PrivOpNew<T, void_t<decltype((void)(new T(dv<void *>())))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(PrivOpNew<Any>::v);
static_assert(!PrivOpNew<PrivNew>::v);
template <class T, class = void, class = int> struct Narrow { static constexpr bool v = false; };
template <class T> struct Narrow<T, void_t<decltype((void)(T{dv<double>()}))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(Narrow<double>::v);
static_assert(!Narrow<int>::v);
static_assert(!Narrow<Two>::v);
template <class T, class = void, class = int> struct Desig { static constexpr bool v = false; };
template <class T> struct Desig<T, void_t<decltype((void)(T{.a = 1, .zz = 2}))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(!Desig<Two>::v);
template <class T, class = void, class = int> struct Excess { static constexpr bool v = false; };
template <class T> struct Excess<T, void_t<decltype((void)(T{1, 2}))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(Excess<Two>::v);
static_assert(!Excess<int>::v);
template <class T, class = void, class = int> struct CallDtor { static constexpr bool v = false; };
template <class T> struct CallDtor<T, void_t<decltype((void)(dv<T (*)()>()()))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(CallDtor<Any>::v);
static_assert(!CallDtor<NoDtor>::v);
static_assert(!CallDtor<PrivDtor>::v);
template <class T, class = void, class = int> struct Incr { static constexpr bool v = false; };
template <class T> struct Incr<T, void_t<decltype((void)(++dv<T &>()))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(Incr<int>::v);
static_assert(!Incr<bool>::v);

// (3) The twins that always read `failed`.
template <class T, class = void, class = int> struct Call { static constexpr bool v = false; };
template <class T> struct Call<T, void_t<decltype((void)(dv<void (*)(T)>()(dv<void *>())))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(Call<Any>::v);
static_assert(!Call<int>::v);
template <class T, class = void, class = int> struct NewCtor { static constexpr bool v = false; };
template <class T> struct NewCtor<T, void_t<decltype((void)(new T(dv<void *>())))>, typename Ok<int>::type> { static constexpr bool v = true; };
static_assert(NewCtor<Any>::v);
static_assert(!NewCtor<NoCtor>::v);

// (4) A type, a template-id and an array bound.
template <class T, class = void, class = int> struct PrivType { static constexpr bool v = false; };
template <class T> struct PrivType<T, void_t<typename T::type>, typename Ok<T>::type> { static constexpr bool v = true; };
static_assert(!PrivType<Pub>::v);
static_assert(!PrivType<Prv>::v);
template <class T, class = int> struct Last { static constexpr bool v = false; };
template <class T> struct Last<Ok<T>, typename T::type> { static constexpr bool v = true; };
static_assert(Last<Ok<Pub>>::v);
static_assert(!Last<Ok<Prv>>::v);

// (5) Two failed slots, with a slot that did not fail between them.
template <class T, class = void, class = int, class = void> struct Both { static constexpr bool v = false; };
template <class T> struct Both<T, void_t<decltype(new T{dv<void *>()})>, typename Ok<int>::type, void_t<decltype(T{dv<void *>()})>> { static constexpr bool v = true; };
static_assert(Both<Any>::v);
static_assert(!Both<NoCtor>::v);

// (6) One slot holds a whole pack expansion.
template <class, class...> struct Pack { static constexpr bool v = false; };
template <class... T> struct Pack<Ok<void(T...)>, void_t<decltype(new T{dv<void *>()})>...> { static constexpr bool v = true; };
static_assert(Pack<Ok<void(Any, Any)>, void, void>::v);
static_assert(!Pack<Ok<void(Any, NoCtor)>, void, void>::v);
static_assert(!Pack<Ok<void(NoCtor, Any)>, void, void>::v);

// (7) The types of non-type parameters: one slot each, and one slot per
// element of a pack.
template <class, auto, auto> struct Param { static constexpr bool v = false; };
template <class T, decltype((void)(new T{dv<void *>()}), 1) N, typename Ok<int>::type M> struct Param<Ok<T>, N, M> { static constexpr bool v = true; };
static_assert(Param<Ok<Any>, 1, 2>::v);
static_assert(!Param<Ok<NoCtor>, 1, 2>::v);
template <class, auto...> struct Params { static constexpr bool v = false; };
template <class... T, decltype((void)(new T{dv<void *>()}), 1)... N> struct Params<Ok<void(T...)>, N...> { static constexpr bool v = true; };
static_assert(Params<Ok<void(Any, Any)>, 1, 2>::v);
static_assert(!Params<Ok<void(Any, NoCtor, Any)>, 1, 2, 3>::v);
static_assert(Params<Ok<void()>>::v);
template <class, auto> struct PrivParam { static constexpr bool v = false; };
template <class T, typename T::type N> struct PrivParam<Ok<T>, N> { static constexpr bool v = true; };
static_assert(PrivParam<Ok<Pub>, 1>::v);
static_assert(!PrivParam<Ok<Prv>, 1>::v);

// (8) A variable template's partial specialization.
template <class T, class = void> constexpr bool var = false;
template <class T> constexpr bool var<T, void_t<decltype(new T{dv<void *>()})>> = true;
static_assert(var<Any>);
static_assert(!var<NoCtor>);
