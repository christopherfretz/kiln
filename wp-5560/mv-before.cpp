using info = decltype(^^int);
namespace a { int f(); template<info R> int call(); int h() { return call<^^f>(); } }
