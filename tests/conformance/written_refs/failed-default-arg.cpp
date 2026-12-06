// A failed class-template default argument commits its Failed key and links
// to callers that depend on it.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-default-arg.refs

struct X {
#ifdef PROOF
  using type = int;
#endif
};

template<class T, class U = typename T::type> struct W { using value_type = U; };
template<class T> int f(T, W<T> * = nullptr) { return 1; }
long f(...) { return 0; }

template<class T> concept HasW = requires { typename W<T>; };

int use() { return f(X{}); }
#ifdef PROOF
static_assert(HasW<X>);
static_assert(__is_same(decltype(f(X{})), int));
#else
static_assert(!HasW<X>);
static_assert(__is_same(decltype(f(X{})), long));
#endif
