// WP-5674: as var_template_named_only.cpp for thread storage duration
// ([basic.stc.thread]): a specialization that is only named has no storage,
// no guard, no initialization function and no wrapper.
struct P { P(int); ~P(); int id; };
template<int I> thread_local P tls = P(I);
template<int I> inline thread_local P itls = P(I);
template<int I> static thread_local P stls = P(I);
template<int I> [[gnu::used]] thread_local int utls = I;
struct M { template<int I> static inline thread_local P in = P(I); template<int I> static thread_local P out; };
template<int I> thread_local P M::out = P(I);
unsigned long size = sizeof(tls<1>) + sizeof(itls<1>) + sizeof(stls<1>) + sizeof(utls<1>) + sizeof(M::in<1>) + sizeof(M::out<1>);
template<class T> concept Names = requires { tls<2>; itls<2>; stls<2>; utls<2>; M::in<2>; M::out<2>; };
int constraint = Names<int>;
// Control: used after the mention.
int used() { return tls<1>.id + itls<1>.id + utls<1> + M::in<1>.id + M::out<1>.id; }
