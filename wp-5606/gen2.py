M='int main(){ return g(); }\n'
P={}
P['r_sb_tuple']='''namespace std{ template<class T> struct tuple_size; template<unsigned long N,class T> struct tuple_element; }
extern const int a30,a55; struct Q{}; 
template<> struct std::tuple_size<const Q>{ static constexpr int value=1; };
template<> struct std::tuple_element<0,const Q>{ using type=const int&; };
template<int N> constexpr const int& get(const Q&);
int g(){ const auto [a]=Q{}; return a; }
template<int N> constexpr const int& get(const Q&){ return __builtin_is_constant_evaluated()?a30:a55; }
extern const int a30=30,a55=55;
'''+M
P['r_ref_member']='''struct S{ int a30=30,a55=55; }; extern S s; constexpr int& pick(int);
int g(){ int& v=pick(0); return v; }
constexpr int& pick(int){ return __builtin_is_constant_evaluated()?s.a30:s.a55; }
S s;
'''+M
P['c_init']='constexpr int f(int);\nint g(){ auto l=[v=f(0)]{ return v; }; return l(); }\nconstexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }\n'+M
P['e_spec']='''template<class T> constexpr int f(T);
int g(){ const int v=f(0); return +v; }
template<> constexpr int f<int>(int);
template<class T> constexpr int f(T){ return 1; }
template<> constexpr int f<int>(int){ return __builtin_is_constant_evaluated()?30:55; }
'''+M
P['e_lambda_late']='struct S{ int g(){ auto l=[]{ const int v=f(0); return +v; }; return l(); }\n static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };\nint main(){ return S().g(); }\n'
P['e_friend_inclass']='struct S{ friend int g(){ const int v=S::f(0); return +v; }\n static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };\nint g();\n'+M
P['e_inclass_sdm']='struct S{ static int g(){ const int v=__builtin_is_constant_evaluated()?k:55; return +v; }\n static constexpr int k=30; };\nint main(){ return S::g(); }\n'
P['e_inclass_dflt']='struct S{ static int g(){ const int v=S{}.m; return +v; }\n int m=__builtin_is_constant_evaluated()?30:55; };\nint main(){ return S::g(); }\n'
P['e_inclass_bits']='struct S{ enum F{A=1}; static int g(){ const F v=A|A; return v==A?55:(int)v; }\n friend constexpr F operator|(F,F){ return __builtin_is_constant_evaluated()?F(0):A; } };\nint main(){ return S::g(); }\n'
P['e_defctor']='struct S{ static int g(){ const int v=S().m; return +v; }\n constexpr S():m(__builtin_is_constant_evaluated()?30:55){} int m; };\nint main(){ return S::g(); }\n'
P['e_member_later_ool']='struct S{ constexpr int size() const; int g() const { const int v=S().size(); return +v; } };\nconstexpr int S::size() const { return __builtin_is_constant_evaluated()?30:55; }\nint main(){ return S().g(); }\n'
for n,s in P.items(): open('p/'+n+'.cpp','w').write(s)
o=open('order.txt').read().split()
o+=[n for n in P if n not in o]; open('order.txt','w').write('\n'.join(o)+'\n')
