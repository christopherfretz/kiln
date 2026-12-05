// Each expansion contributes its own written occurrence to the partial key.
//@ std: c++26
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-partial-macro-occurrences.refs

template<class...> using Void = void;
struct Base { struct X {}; };
namespace n { struct S : Base { struct X {}; }; }
struct Missing {};

#define PASS(arg) arg
#define WHOLE typename T::X
#define TWICE(arg) arg, arg

template<class T, class = void> struct Single { static constexpr bool match = false; };
template<class T>
struct Single<T, Void<PASS(typename T::X)>> { static constexpr bool match = true; };

template<class T, class = void> struct Mixed {};
template<class T>
struct Mixed<T, Void<PASS(typename T::X), typename T::X, PASS(typename T::X)>> {
  static constexpr bool match = true;
};

template<class T, class = void> struct Whole {};
template<class T>
struct Whole<T, Void<WHOLE>> { static constexpr bool match = true; };

template<class T, class = void> struct Duplicated {};
template<class T>
struct Duplicated<T, Void<TWICE(typename T::X)>> { static constexpr bool match = true; };

static_assert(Single<n::S>::match && !Single<Missing>::match);
static_assert(Mixed<n::S>::match && Whole<n::S>::match && Duplicated<n::S>::match);

// The expression's own scope advances the argument-list occurrence cursor.
template<class T, int = 1, class = void> struct Nested {};
template<class T>
struct Nested<T, sizeof(PASS(typename T::X)), Void<PASS(typename T::X)>> {
  static constexpr bool match = true;
};
static_assert(Nested<n::S>::match);

template<class T, class = void> constexpr bool variable = false;
template<class T> constexpr bool variable<T, Void<PASS(typename T::X)>> = true;
static_assert(variable<n::S>);
