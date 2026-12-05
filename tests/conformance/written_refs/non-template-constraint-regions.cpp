// Instantiated constructors, members and friends use the written clause's region.
//@ std: c++20
//@ written-refs: non-template-constraint-regions.refs
//@ args: -fkiln-written-ref-keys
template<class T> concept HasValue = requires { T::value; };
template<class T> struct S {
  S() requires HasValue<typename T::Q> = default;
  int begin() const requires HasValue<typename T::Q> { return 0; }
  friend bool operator==(S, S) requires HasValue<typename T::Q> { return true; }
};
struct Has { using Q = Has; static constexpr bool value = true; };
struct Lacks { using Q = Lacks; };
struct Missing {};
template<class T> concept Defaulted = requires { T{}; };
template<class T> concept Begins = requires(T a) { a.begin(); };
template<class T> concept Compares = requires(T a) { a == a; };
static_assert(Defaulted<S<Has>> && Begins<S<Has>> && Compares<S<Has>>);
static_assert(!Defaulted<S<Lacks>> && !Begins<S<Lacks>> && !Compares<S<Lacks>>);
static_assert(!Defaulted<S<Missing>> && !Begins<S<Missing>> && !Compares<S<Missing>>);
