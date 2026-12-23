using info = decltype(^^int);
namespace b { int f(int); }
namespace b { int f(); template<info R> int call(); int h() { return call<^^f>(); } }
