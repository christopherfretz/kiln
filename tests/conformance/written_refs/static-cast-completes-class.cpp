//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: static-cast-completes-class.refs

// WP-6353: a `static_cast` to a reference to the operand's own class
// completes the class, so the rows of its body (`in_body`, `spec=X<..>`) are
// there as for `sizeof(u)`. No row of the key that asked names the class, so
// the key counts one miss for it (WP-6366) and is not certified. The C-style
// cast completes nothing: `X<.., 3>` has no rows, and its key is certified.
int *in_body(int);
int kk(int *);

template <class T, int N> struct X {
  T *p;
  decltype(in_body(T{})) w();
};
template <class T, class U> concept Cast = requires(T t, U &u) { static_cast<U &>(u); kk(t); };
template <class T, class U> concept Comma = requires(T t, U &u) { (void)static_cast<U &>(u), kk(t); };
template <class T, class U> concept Size = requires(T t, U &u) { sizeof(u); kk(t); };
template <class T, class U> concept CStyle = requires(T t, U &u) { (U &)u; kk(t); };

constexpr bool a = Cast<int *, X<int, 0>>;
constexpr bool b = Comma<int *, X<int, 1>>;
constexpr bool c = Size<int *, X<int, 2>>;
constexpr bool d = CStyle<int *, X<int, 3>>;
