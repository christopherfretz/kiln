//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: static-cast-completes-class.refs

// WP-6353: a `static_cast` to a reference to the operand's own class
// completes the class, so the rows of the class's body (`in_body`, under
// `spec=X<..>`) are there as they are for `sizeof(u)`. As for every
// completion the key that asked for it has no row of its own for it. The
// C-style cast completes nothing, and `X<.., 3>` has no rows.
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
