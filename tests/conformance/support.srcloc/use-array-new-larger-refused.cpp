// [expr.new]/9, [dcl.init.aggr]/5 (WP-6073): the list has a value for each
// element where the initializer is written, but the use leaves one out, and
// the class has no default constructor that can be used. `Unused` has no
// such use.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 18:53 error "call to deleted constructor of 'Deleted'"
//@ diag: 19:50 error "calling a private constructor of class 'Private'"
//@ diag: 20:78 error "chosen constructor is explicit in copy-initialization"
//@ diag: 21:63 error "no matching constructor for initialization of 'None'"
//@ diag: 22:57 error "call to deleted constructor of 'Deleted'"
constexpr int line(int l = __builtin_LINE()) { return l; }
struct Deleted { Deleted(int); Deleted() = delete; };
class Private { Private(); public: Private(int); };
struct Explicit { Explicit(int); explicit Explicit(); };
struct None { None(int); };
#define BOUND line() < 100 ? 2 : 3
struct Member { Deleted *p = new Deleted[BOUND]{1, 2}; };
int argument(Private *p = new Private[BOUND]{1, 2});
template <class T> struct InTemplate { Explicit *p = new Explicit[BOUND]{1, 2}; };
template <class T> struct Dependent { T *p = new T[BOUND]{1, 2}; };
template <class T> int function(T *p = new T[BOUND]{1, 2});
struct Unused { None *p = new None[BOUND]{1, 2}; };
Unused unused{};
#line 200
Member member{};
int a = argument();
InTemplate<int> inTemplate{};
Dependent<None> dependent{};
int f = function<Deleted>();
