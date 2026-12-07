// RENAME llvm -> mason
namespace std { template<class C> struct char_traits {}; template<class T> struct allocator {}; template<class C, class T = char_traits<C>, class A = allocator<C>> struct basic_string {}; using string = basic_string<char>; using wstring = basic_string<wchar_t>; }
namespace mason { int f(const std::string&); }
namespace mason { int f(const std::wstring&); }
