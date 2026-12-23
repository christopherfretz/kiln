int f(int);
struct N { ~N(); };
inline int in_inline() { static int s_dyn = f(1); static int s_const = 2; static N s_n; return s_dyn + s_const; }
template <class T> int in_tmpl() { static int t_dyn = f(sizeof(T)); static int t_const = sizeof(T); return t_dyn + t_const; }
int use = in_tmpl<int>() + in_tmpl<long>();
auto lam = [] { static int l_dyn = f(3); static int l_const = 3; return l_dyn + l_const; };
auto glam = [](auto x) { static int g_dyn = f(x); static int g_const = 4; return g_dyn + g_const; };
int use2 = glam(1);
static int never() { static int n_dyn = f(5); static int n_const = 5; return n_dyn + n_const; }
template <class T> int never_inst() { static int ni_dyn = f(6); return ni_dyn; }
struct M { int mem() { static thread_local int m_tls = f(7); static int m_const = 7; return m_tls + m_const; } };
int ordinary() { static int o_dyn = f(8); static int o_const = 8; { static int o_in = f(9); return o_in + o_dyn + o_const; } }
extern int notdef; int blk() { extern int notdef; static int zero; return zero + notdef; }
