// RENAME llvm -> mason
namespace sx { template<class C> struct basic_sv { const C* p; }; using sv = basic_sv<char>; using wsv = basic_sv<wchar_t>; }
namespace mason { void f(sx::sv); }
namespace mason { void f(sx::wsv); }
