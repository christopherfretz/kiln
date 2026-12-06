//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-key-header-identities.refs

struct Fixed { using type = int; };
template<class T, class F = Fixed, class D = typename F::type> struct TypeKey {};
template<auto V, class F = Fixed, class D = typename F::type> struct ValueKey {};

// The current primary and partial-specialization scopes both contain x.
template<class T> struct C {
  static constexpr int x = 0;
  using Use = ValueKey<(x + sizeof(T))>;
};
template<class T> struct C<T*> {
  static constexpr int x = 0;
  using Use = ValueKey<(x + sizeof(T))>;
};

// The partials have identical patterns but distinct template heads.
template<class T> struct D;
template<class T> requires (sizeof(T) > 0) struct D<T*> {
  static constexpr int x = 0;
  using Use = ValueKey<(x + sizeof(T))>;
};
template<class T> requires (sizeof(T) > 1) struct D<T*> {
  static constexpr int x = 0;
  using Use = ValueKey<(x + sizeof(T))>;
};

// b has a different position in the two parameter lists.
template<class T> void g(T a, T b) { TypeKey<decltype(b)> use; }
template<class T> void h(T b) { TypeKey<decltype(b)> use; }

// Each pair's local L differs by its declaring function template.
template<class T> int result(T) { struct L {}; TypeKey<L> use; return 0; }
template<class T> char result(T) { struct L {}; TypeKey<L> use; return 0; }
template<class T> int head(T) { struct L {}; TypeKey<L> use; return 0; }
template<class T, class U = void> int head(T) { struct L {}; TypeKey<L> use; return 0; }
template<class T> requires (sizeof(T) > 1)
int constrained(T) { struct L {}; TypeKey<L> use; return 0; }
template<class T> requires (sizeof(T) > 2)
int constrained(T) { struct L {}; TypeKey<L> use; return 0; }

#define LOCAL_RETURN(R) template<class T> R macro_result(T) { struct L {}; TypeKey<L> use; return 0; }
#define LOCAL_RETURNS LOCAL_RETURN(int) LOCAL_RETURN(char)
LOCAL_RETURNS

template<class T> void closure_parameter(decltype([] {}) parameter) {
  using Use = TypeKey<decltype(parameter)>;
}

template<class T> auto v = [] {};
using VarInt = TypeKey<decltype(v<int>)>;
using VarLong = TypeKey<decltype(v<long>)>;

// Each use of X's default supplies a fresh closure.
template<class T, class = decltype([]{})> struct X {};
using DefaultLambdaA = TypeKey<X<int>>;
using DefaultLambdaB = TypeKey<X<int>>;

template<class, class> struct Pair {};
// One alias declaration owns both closures in the same expansion.
#define LAMBDA() [] {}
#define LAMBDAS using MacroLambda = Pair<TypeKey<decltype(LAMBDA())>, TypeKey<decltype(LAMBDA())>>;
LAMBDAS

#define TAG() struct {}
#define UNNAMED TAG() unnamed_a; TAG() unnamed_b;
UNNAMED
using UnnamedA = TypeKey<decltype(unnamed_a)>;
using UnnamedB = TypeKey<decltype(unnamed_b)>;

#line 10 "repeated.h"
struct {} mapped_a;
#line 10 "repeated.h"
struct {} mapped_b;
using MappedA = TypeKey<decltype(mapped_a)>;
using MappedB = TypeKey<decltype(mapped_b)>;
