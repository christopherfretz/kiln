template<int*> struct X {};
template<int (*)()> struct Y {};
struct S { static int sa, sb, sc, sd, se, sg, sh; static int fa(); static int fb(); static int fc(); };
S gs;
int n1(S s) { X<&s.sa> x; return 0; }
int n2() { X<&gs.sb> x; return 0; }
template<class T> int t1(S s) { X<&s.sc> x; return 0; }
int u1 = t1<int>(S());
template<class T> int t2() { X<&gs.sd> x; return 0; }
int u2 = t2<int>();
template<class T> int t3() { X<&gs.se> x; return 0; }
int n3(S s) { Y<&s.fa> y; Y<s.fb> z; return 0; }
template<class T> int t4() { Y<&gs.fc> y; return 0; }
int u4 = t4<int>();
int n5() { int a[&gs.sg != nullptr ? 2 : 1]; return sizeof a; }
template<class T> int t6() { int a[&gs.sh != nullptr ? 2 : 1]; return sizeof a; }
int u6 = t6<int>();
