// [temp.param]/12, [temp.arg.general]/9. A default keeps one key across
// redeclarations, including when it was first written on a later one.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: default-argument-redeclarations.refs

template<class T> struct Traits {};
template<class T> struct Alloc {};
template<class T, class U = Traits<T>, class V = Alloc<T>> struct Box;
template<class T> using BoxUse = Box<T>;
using Before = Box<int>;
using BeforeAlias = BoxUse<long>;
template<class T, class U, class V> struct Box;
using Middle = Box<int>;
template<class T, class U, class V> struct Box {};
using After = Box<int>;
using AfterAlias = BoxUse<long>;
static_assert(__is_same(Before, Middle) && __is_same(Middle, After));
static_assert(__is_same(BeforeAlias, AfterAlias));

struct Bound { using X = int; };
template<class T, class U = typename T::X> struct Member;
using MemberBefore = Member<Bound>;
template<class T, class U> struct Member {};
using MemberAfter = Member<Bound>;
static_assert(__is_same(MemberBefore, MemberAfter));

template<class T, class U> struct Late;
using LateExplicit = Late<Bound, int>;
template<class T, class U = typename T::X> struct Late;
using LateAdded = Late<Bound>;
template<class T, class U> struct Late {};
using LateInherited = Late<Bound>;
static_assert(__is_same(LateExplicit, LateAdded) && __is_same(LateAdded, LateInherited));

template<class T, class U = typename T::X> extern U variable;
using VariableBefore = decltype(variable<Bound>);
template<class T, class U> U variable = 0;
using VariableAfter = decltype(variable<Bound>);
static_assert(__is_same(VariableBefore, VariableAfter));

template<class T, class U = typename T::X> U function(T);
template<class T> concept FunctionBefore = requires(T t) { function(t); };
static_assert(FunctionBefore<Bound>);
template<class T, class U> U function(T) { return U{}; }
template<class T> concept FunctionAfter = requires(T t) { function(t); };
static_assert(FunctionAfter<Bound>);

struct Counted { static constexpr unsigned size = 4; };
template<unsigned N, class L, bool = (N <= L::size)> struct Select {};
using ConcreteSelect = Select<1, Counted>;
static_assert(__is_same(ConcreteSelect, Select<1, Counted, true>));

template<class T> struct Flag;
template<> struct Flag<void> { static constexpr bool value = true; };
template<class A, class R, bool = Flag<R>::value> struct Impl {};
using ConcreteImpl = Impl<int, void>;
static_assert(__is_same(ConcreteImpl, Impl<int, void, true>));
