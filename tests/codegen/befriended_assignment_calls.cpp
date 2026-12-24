// [class.friend]/1, [class.copy.assign], [class.temporary]/3, Itanium C++ ABI
// 3.1.1: befriending another class's copy or move assignment or destructor
// leaves the class trivially copyable: it is passed and returned in registers
// and assigned by a memcpy (WP-5993).
struct M { M& operator=(M&&); M& operator=(const M&); virtual ~M(); };
struct Move { friend M& M::operator=(M&&); int i; };
struct Copy { friend M& M::operator=(const M&); int i, j; };
struct Dtor { friend M::~M(); long a, b; };
Move make_move();
int take(Move);
int f() { return take(make_move()); }
Copy make_copy();
int take(Copy);
int g(Copy& a, const Copy& b) { a = b; return take(make_copy()); }
Dtor make_dtor();
long take(Dtor);
long h() { return take(make_dtor()); }
template <class T> struct A { friend M& M::operator=(M&&); friend M::~M(); T t; };
A<int> make_a();
int take(A<int>);
int k() { return take(make_a()); }
