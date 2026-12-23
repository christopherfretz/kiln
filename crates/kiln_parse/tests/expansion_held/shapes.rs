// The shapes of an expansion statement (WP-5619): seven of the iterating
// form, its variants, and the other forms. `vars` lists the variables sema
// made: `NAME I+N`, `I` of them with an initializer and `N` without one;
// `[]` is a structured binding declaration.
&[
    Shape {
        name: "constexpr",
        src: r#"struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
template <class T> int f() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }
int u = f<int>();
"#,
        vars: "__b 0+1, __begin 1+0, __end 0+1, __iter 2+0, __range 1+0",
    },
    Shape {
        name: "auto",
        src: r#"struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
template <class T> int f() { int r = 0; template for (auto v : gr) { r += v; } return r; }
int u = f<int>();
"#,
        vars: "__b 0+1, __begin 1+0, __end 0+1, __iter 2+0, __range 1+0",
    },
    Shape {
        name: "run-time range",
        src: r#"struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
int f(R p) { int r = 0; template for (auto v : p) { r += v; } return r; }
int u = f(gr);
"#,
        vars: "__b 0+1, __begin 1+0, __end 0+1, __iter 2+0, __range 1+0",
    },
    Shape {
        name: "in a template",
        src: r#"struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
template <class T> struct S { static int f() { int r = 0; template for (constexpr T v : gr) { r += v; } return r; } };
int u = S<int>::f() + S<long>::f();
"#,
        vars: "__b 0+2, __begin 2+0, __end 0+2, __iter 4+0, __range 2+0",
    },
    Shape {
        name: "dependent range",
        src: r#"struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
template <class T> int f(const T &p) { int r = 0; template for (auto v : p) { r += v; } return r; }
int u = f(gr);
template <const auto &G> int g() { int r = 0; template for (constexpr int v : G) { r += v; } return r; }
int u2 = g<gr>();
"#,
        vars: "__b 0+2, __begin 2+0, __end 0+2, __iter 4+0, __range 2+0",
    },
    Shape {
        name: "empty range",
        src: r#"struct E { constexpr const int *begin() const { return nullptr; } constexpr const int *end() const { return nullptr; } }; constexpr E ge{};
template <class T> int f() { int r = 0; template for (constexpr int v : ge) { r += v; } return r; }
int u = f<int>();
"#,
        vars: "__b 0+1, __begin 1+0, __end 0+1, __range 1+0",
    },
    Shape {
        name: "no usable end - begin",
        src: r#"namespace q {
struct It {
  const int *p;
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
};
constexpr It operator+(It a, long n) { return {a.p + n}; }
constexpr long operator-(It a, It b) { return a.p - b.p; }
constexpr bool operator!=(It a, It b) { return a.p != b.p; }
struct R { int d[2]; };
constexpr It begin(const R &r) { return {r.d}; }
constexpr It end(const R &r) { return {r.d + 2}; }
struct Z {};
constexpr It begin(const Z &) { return {nullptr}; }
constexpr It end(const Z &) { return {nullptr}; }
}
constexpr q::R qr{{1, 2}}; constexpr q::Z qz{};
template <class T> int f() { int r = 0; template for (constexpr int v : qr) { r += v; } return r; }
int u = f<int>();
"#,
        vars: "__b 0+1, __begin 1+0, __end 0+1, __iter 2+1, __range 1+0",
    },
    Shape {
        name: "no usable end - begin, empty",
        src: r#"namespace q {
struct It {
  const int *p;
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
};
constexpr It operator+(It a, long n) { return {a.p + n}; }
constexpr long operator-(It a, It b) { return a.p - b.p; }
constexpr bool operator!=(It a, It b) { return a.p != b.p; }
struct R { int d[2]; };
constexpr It begin(const R &r) { return {r.d}; }
constexpr It end(const R &r) { return {r.d + 2}; }
struct Z {};
constexpr It begin(const Z &) { return {nullptr}; }
constexpr It end(const Z &) { return {nullptr}; }
}
constexpr q::R qr{{1, 2}}; constexpr q::Z qz{};
template <class T> int f() { int r = 0; template for (constexpr int v : qz) { r += v; } return r; }
int u = f<int>();
"#,
        vars: "__b 0+1, __begin 1+0, __end 0+1, __range 1+0",
    },
    Shape {
        name: "no usable end - begin, auto",
        src: r#"namespace q {
struct It {
  const int *p;
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
};
constexpr It operator+(It a, long n) { return {a.p + n}; }
constexpr long operator-(It a, It b) { return a.p - b.p; }
constexpr bool operator!=(It a, It b) { return a.p != b.p; }
struct R { int d[2]; };
constexpr It begin(const R &r) { return {r.d}; }
constexpr It end(const R &r) { return {r.d + 2}; }
struct Z {};
constexpr It begin(const Z &) { return {nullptr}; }
constexpr It end(const Z &) { return {nullptr}; }
}
constexpr q::R qr{{1, 2}}; constexpr q::Z qz{};
int f(q::R p) { int r = 0; template for (auto v : p) { r += v; } return r; }
int u = f(qr);
"#,
        vars: "__b 0+1, __begin 1+0, __end 0+1, __idx 0+1, __iter 2+0, __range 1+0",
    },
    Shape {
        name: "the one-pass count fails",
        src: r#"struct It2 { const int *p; constexpr int operator*() const { return *p; } };
struct It {
  const int *p;
  constexpr It &operator++() { ++p; return *this; }
  constexpr It2 operator+(long n) const { return {p + n}; }
  constexpr long operator-(It o) const { return p - o.p; }
  constexpr bool operator!=(It o) const { return p != o.p; }
};
constexpr bool operator!=(It2 &&a, It b) { return a.p != b.p; }
struct R { int d[2]; constexpr It begin() const { return {d}; } constexpr It end() const { return {d + 2}; } }; constexpr R gr{{3, 4}};
template <class T> int f() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }
int u = f<int>();
"#,
        vars: "__b 0+1, __begin 1+0, __end 0+1, __idx 0+1, __iter 2+2, __range 1+0",
    },
    Shape {
        name: "list",
        src: r#"struct P { int a, b; };
template <class T> int f() { int r = 0; template for (auto v : {1, 2, 3}) { r += v; } template for (auto [a, b] : {P{1, 2}, P{3, 4}}) { r += a + b; } return r; }
int u = f<int>();
int g() { int r = 0; template for (constexpr int v : {1, 2, 3}) { r += v; } return r; }
"#,
        vars: "",
    },
    Shape {
        name: "members",
        src: r#"struct P { int a, b; }; P gp{1, 2}; constexpr P cp{1, 2}; constexpr int arr[2] = {1, 2};
template <class T> int f() { int r = 0; P p{1, 2}; template for (auto v : p) { r += v; } template for (auto v : gp) { r += v; } return r; }
int u = f<int>();
template <class T> int g() { int r = 0; template for (constexpr auto v : cp) { r += v; } template for (constexpr auto v : arr) { r += v; } return r; }
int u2 = g<int>();
int h() { int r = 0; template for (constexpr auto v : cp) { r += v; } return r; }
"#,
        vars: "[] 5+0",
    },
    Shape {
        name: "local constexpr tuple",
        src: r#"namespace std { template <class T> struct tuple_size; template <unsigned long I, class T> struct tuple_element; }
struct P { int x, y; template <unsigned long I> constexpr const int &get() const { return I ? y : x; } };
template <> struct std::tuple_size<P> { static constexpr unsigned long value = 2; };
template <> struct std::tuple_size<const P> { static constexpr unsigned long value = 2; };
template <unsigned long I> struct std::tuple_element<I, P> { using type = int; };
template <unsigned long I> struct std::tuple_element<I, const P> { using type = const int; };
int f() { int r = 0; constexpr P t{3, 4}; template for (constexpr auto x : t) { r += x; } return r; }
template <class T> int g() { int r = 0; constexpr P t{3, 4}; template for (constexpr auto x : t) { r += x; } return r; }
int u = f() + g<int>();
"#,
        vars: "[] 2+2, __u 4+4",
    },
    Shape {
        name: "pack",
        src: r#"template <class... Ts> int f(Ts... ts) { int r = 0; template for (auto v : {ts...}) { r += v; } return r; }
int u = f(1, 2L, 'c');
template <int... Is> int g() { int r = 0; template for (constexpr int v : {Is...}) { r += v; } return r; }
int u2 = g<1, 2, 3>();
"#,
        vars: "",
    },
]
