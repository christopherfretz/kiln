namespace legacy {
namespace detail { int f(int a) { return a; } }
namespace fresh { int h() { return 5; } }
int g() { return detail::f(1) + fresh::h(); }
}
namespace acme {
namespace detail { int f(long a) { return a != 0; } }
int there() { return detail::f(2L); }
}
