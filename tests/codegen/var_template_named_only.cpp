// WP-5674: [temp.inst]/4, /7: a variable template specialization named only
// in an unevaluated operand is declared and its definition is not
// instantiated, so the unit neither defines nor mentions it: no storage, no
// guard, no initializer, no start-up entry, whatever its type's destructor
// or its attributes. `used` below is the control: the same variables, used.
struct P { P(int); ~P(); int id; };
struct D { D(); ~D(); };
struct Agg { P p; int n; };
struct Plain { int a; ~Plain(); };

template<int I> P plain = P(I);
template<int I> const P constant = P(I);
template<int I> static P internal = P(I);
template<int I> inline P inl = P(I);
template<int I> inline const P inlc = P(I);
template<int I> D defaulted;
template<int I> Plain uninitialized;
template<int I> P braced{I};
template<int I> P array[2] = {I, I};
template<int I> Agg aggregate = {I, I};
template<class T> P typed = P(sizeof(T));
template<class T> P typed<T *> = P(0);
template<int I> extern P later;
template<int I> P later = P(I);
namespace n { template<int I> P inner = P(I); namespace { template<int I> P hidden = P(I); } }
template<int I> [[gnu::used]] P kept = P(I);
template<int I> [[gnu::used]] int kept_int = I;
template<int I> [[gnu::used]] int kept_zero;
template<int I> [[clang::no_destroy]] P immortal = P(I);
template<int I> [[gnu::init_priority(200)]] P early = P(I);

#define ALL(I) F(plain<I>) F(constant<I>) F(internal<I>) F(inl<I>) F(inlc<I>) F(defaulted<I>) F(uninitialized<I>) \
  F(braced<I>) F(aggregate<I>) F(typed<char[I]>) F(typed<char (*)[I]>) F(later<I>) F(n::inner<I>) \
  F(n::hidden<I>) F(kept<I>) F(kept_int<I>) F(kept_zero<I>) F(early<I>)

// [expr.sizeof], [dcl.type.decltype], [expr.unary.noexcept].
#define F(v) + sizeof(v)
unsigned long size = sizeof(immortal<1>) + sizeof(array<1>) ALL(1);
#undef F
#define F(v) + sizeof(decltype(v) *)
unsigned long type = 0 ALL(2);
#undef F
#define F(v) + noexcept(v)
int nothrow() { return 0 ALL(3); }
#undef F
// [expr.prim.req], [temp.concept], [dcl.pre]/10, and in a template.
#define F(v) v;
template<class T> concept Names = requires { ALL(4) };
int constraint = Names<int>;
#undef F
#define F(v) + sizeof(v)
static_assert(sizeof(char[0 ALL(5)]) != 0);
template<class T> int in_template() { return sizeof(T) ALL(6); }
int instance = in_template<int>();
#undef F

// Control: a use instantiates the definition, before or after a mention.
void take(const void *);
#define F(v) take(&v);
void used() { ALL(1) ALL(7) }
#undef F
#define F(v) + sizeof(v)
unsigned long after = 0 ALL(7);
