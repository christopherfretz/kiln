// [class.friend]/9: the valid half of
// friend-spec-access-per-instantiation.cpp: only the specialization that B
// befriends is instantiated (clang 19/22 and GCC 13/14/16.1 accept). WP-5928.
//@ args: -std=c++20
//@ strict-diags
template<class> struct A;
class B { friend struct A<long>; template<class T> int m(T); template<class T> B(T); };
template<class T> struct A { friend int B::m(int); friend B::B(int); };
A<long> ok;
