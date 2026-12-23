// More rows of macro-end-table-run.cpp (see macro-end-rows.inc): default
// arguments that hold immediate invocations, implicit constructions, and
// line splices before the closing parenthesis.
#undef ID
#undef M2
#define ID(...) __VA_ARGS__
constexpr P d1(P p = ID( cv()  )) { return p; }
constexpr P d2(P p = ID( cvs()  )) { return p; }
constexpr P d3(P p = ID( cv(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())  )) { return p; }
constexpr P d4(std::source_location s = ID( std::source_location::current()  )) { return from(s); }
constexpr P d5(P p = ID( cvs(std::source_location::current())  )) { return p; }
constexpr P d6(P p = d5()) { return p; }
struct M1 { P p = ID( cv()  ); P q = ID( cv(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())  ); P r = ID( cvs(std::source_location::current())  ); P s = d5(); };
struct M2 { P p = ID( cv()  ); P q = ID( cv(__builtin_LINE(), __builtin_COLUMN(), __builtin_FILE())  ); P r = ID( cvs(std::source_location::current())  ); P s = d5(); constexpr M2() {} };
template <int N = ID( __builtin_COLUMN()  )> constexpr int nt() { return N; }
template <class T, int N = ID( pos().c  )> struct NT { static constexpr int v = N; };
template <int N> constexpr int nv() { return N; }
template <class T> constexpr bool cc = requires { requires ID( __builtin_COLUMN()  ) == sizeof(T) * 0 + 0; };
enum En { e1 = ID( __builtin_COLUMN()  ), e2 = ID( pos().c   ) };
struct Bf { unsigned b : ID( __builtin_COLUMN()  ); };
struct Base { P p; constexpr Base(std::source_location s = std::source_location::current()) : p(from(s)) {} };
struct Der : Base { constexpr Der() : ID( Base()  ) {} };
struct Der2 : Base { ID( constexpr Der2() {}  ) };
struct Der3 : Base { using Base::Base; };
struct Der4 : Base {};
struct Mem { Base b; ID( constexpr Mem() {}  ) };
struct Mem2 { Base b; };
#define MKD(n) struct n : Base { constexpr n() = default; };
MKD( Der5  )
struct Cv { P p; constexpr operator P() const { return p; } constexpr Cv(int, std::source_location s = std::source_location::current()) : p(from(s)) {} };
constexpr P viaconv(Cv c) { return c.p; }
constexpr Cv rconv() { return ID( 3  ); }
constexpr Cv rconv2() { ID( return 3;  ) }
struct Arr { P p[2]; };
struct RG { P v[1]; constexpr const P *begin(std::source_location s = std::source_location::current()) { v[0] = from(s); return v; } constexpr const P *end() const { return v + 1; } };
constexpr P range() { RG r{}; for (P p : ID( r  )) return p; return {}; }
constexpr P range2() { RG r{}; ID( for (P p : r) return p;  ) return {}; }
constexpr P range3() { RG r{}; for (P p : r) return p; return {}; }
P f_d1() { CE P v = d1(); return v; }
P f_d2() { CE P v = d2(); return v; }
P f_d3() { CE P v = d3(); return v; }
P f_d4() { CE P v = d4(); return v; }
P f_d5() { CE P v = d5(); return v; }
P f_d6() { CE P v = d6(); return v; }
P f_d1_id() { CE P v = ID( d1()  ); return v; }
P f_d2_id() { CE P v = ID( d2()  ); return v; }
P f_d3_id() { CE P v = ID( d3()  ); return v; }
P f_d4_id() { CE P v = ID( d4()  ); return v; }
P f_d5_id() { CE P v = ID( d5()  ); return v; }
P f_d6_id() { CE P v = ID( d6()  ); return v; }
P f_M1p() { CE P v = M1{}.p; return v; }
P f_M1p_id() { CE P v = ID( M1{}.p  ); return v; }
P f_M2p() { CE P v = M2().p; return v; }
P f_M1q() { CE P v = M1{}.q; return v; }
P f_M1q_id() { CE P v = ID( M1{}.q  ); return v; }
P f_M2q() { CE P v = M2().q; return v; }
P f_M1r() { CE P v = M1{}.r; return v; }
P f_M1r_id() { CE P v = ID( M1{}.r  ); return v; }
P f_M2r() { CE P v = M2().r; return v; }
P f_M1s() { CE P v = M1{}.s; return v; }
P f_M1s_id() { CE P v = ID( M1{}.s  ); return v; }
P f_M2s() { CE P v = M2().s; return v; }
P f_nt() { CE P v = mk(0, nt<>(), ""); return v; }
P f_NT() { CE P v = mk(0, NT<int>::v, ""); return v; }
P f_nv() { CE P v = mk(0, nv<ID( __builtin_COLUMN()  )>(), ""); return v; }
P f_nv2() { CE P v = mk(0, nv<ID( pos().c  )>(), ""); return v; }
P f_e1() { CE P v = mk(0, e1, ""); return v; }
P f_e2() { CE P v = mk(0, e2, ""); return v; }
P f_Der() { CE P v = Der().p; return v; }
P f_Der2() { CE P v = Der2().p; return v; }
P f_Der3() { CE P v = Der3().p; return v; }
P f_Der3_id() { CE P v = ID( Der3()  ).p; return v; }
P f_Der4() { CE P v = Der4{}.p; return v; }
P f_Der4_id() { CE P v = ID( Der4{}  ).p; return v; }
P f_Der4p_id() { CE P v = ID( Der4()  ).p; return v; }
P f_Der5() { CE P v = Der5().p; return v; }
P f_Mem() { CE P v = Mem().b.p; return v; }
P f_Mem2() { CE P v = Mem2{}.b.p; return v; }
P f_Mem2_id() { CE P v = ID( Mem2{}  ).b.p; return v; }
P f_conv() { CE P v = viaconv(ID( 1  )); return v; }
P f_conv2() { CE P v = ID( viaconv( 1 )  ); return v; }
P f_conv3() { CE P v = viaconv({ID( 1  )}); return v; }
P f_rconv() { CE P v = rconv().p; return v; }
P f_rconv2() { CE P v = rconv2().p; return v; }
P f_arr() { CE P v = (Arr{{ ID( pos()  ), pos() }}.p[0]); return v; }
P f_arr1() { CE P v = (Arr{{ ID( pos()  ), pos() }}.p[1]); return v; }
P f_range() { CE P v = range(); return v; }
P f_range2() { CE P v = range2(); return v; }
P f_range3() { CE P v = range3(); return v; }
P f_arrbound() { CE P v = mk(0, sizeof(char[ID( __builtin_COLUMN()  )]), ""); return v; }
P f_align() { CE P v = mk(0, sizeof(Bf), ""); return v; }
P f_noexc() { CE P v = mk(0, noexcept(ID( pos() )), ""); return v; }
P f_cond() { CE P v = ID( 1  ) ? ID( pos()  ) : pos(); return v; }
P f_comma() { CE P v = (ID( (void)0 ), ID( pos()  )); return v; }
P f_stmtnv() { CE P v = ID( P(pos())  ); return v; }
P f_ctad() { CE P v = ID( std::source_location(std::source_location::current())  ).line() ? ID( from(std::source_location::current())  ) : pos(); return v; }
P f_newx() { auto *p = ID( new Base  ); P v = p->p; delete p; return v; }
P f_newy() { auto *p = new ID( Base()  ); P v = p->p; delete p; return v; }
P f_decl() { ID( Base b;  ) return b.p; }
P f_decl2() { Base ID( b  ); return b.p; }
P f_decl3() { Base b ID( {}  ); return b.p; }
P f_decl4() { ID( Base  ) b; return b.p; }
P f_statl() { ID( static Base b;  ) return b.p; }
ID( Base gb;  )
P f_gb() { return gb.p; }
P f_thr() { try { ID( throw Base();  ) } catch (Base &b) { return b.p; } }
P f_cap() { return ID( [b = Base()] { return b.p; }()  ); }
P f_uniq() { return ID( std::make_unique<Base>()  )->p; }
P f_arrnew() { auto *p = ID( new Base[2]  ); P v = p[1].p; delete[] p; return v; }
P f_arrdef() { ID( Base b[2];  ) return b[1].p; }
P f_sp1() { CE P v = ID(pos()\
); return v; }
P f_sp2() { CE P v = ID(pos() \
\
); return v; }
P f_sp3() { CE P v = ID(pos()
\
  ); return v; }
P f_sp4() { CE P v = ID(ID(pos()\
)); return v; }
P f_sp5() { CE P v = ID(ID( pos() )\
); return v; }
// An array in a default argument or default member initializer that is
// copied from a constant at run time has the positions of the use too.
struct Two { P a, b; };
struct In3 { P p[3]; int z; };
struct Ag1 { P a[3] = { pos(), sl(), P(pos()) }; };
struct Ag2 { P a[2][2] = { { pos(), pos() }, { pos(), sl() } }; };
struct Ag3 { In3 a[2] = { { { pos(), pos(), pos() }, 1 }, { { pos(), pos(), sl() }, 2 } }; };
struct Ag4 { std::array<P, 3> a = { pos(), pos(), sl() }; };
struct Ag5 { Two a = { pos(), sl() }; };
struct Ag6 { Two a[2] = { { pos(), sl() }, { pos(), sl() } }; };
struct Ag7 { In3 a = In3{ { pos(), pos(), sl() }, 1 }; };
struct Ag8 { Ag1 x; Ag1 y = {}; Ag1 z[2]; };
struct Ag9 : Ag1 {};
struct Co1 { P a[3] = { pos(), pos(), sl() }; constexpr Co1() {} constexpr Co1(int) {} };
struct Co2 { P a[3]; constexpr Co2() : a{ pos(), pos(), sl() } {} };
struct Co3 { int n; Ag1 x; constexpr Co3() : n(0), x{} {} };
constexpr P at2(In3 a) { return a.p[2]; }
CE P dr1(P p = In3{ { pos(), pos(), sl() }, 1 }.p[2]) { return p; }
CE P dr2(P p = at2({ { pos(), pos(), sl() }, 1 })) { return p; }
CE P dr3(const In3 &a = { { pos(), pos(), sl() }, 1 }) { return a.p[1]; }
CE P dr4(std::array<P, 3> a = { pos(), pos(), sl() }) { return a[2]; }
CE P dr5(const P (&a)[3] = { pos(), pos(), sl() }) { return a[2]; }
CE P dr6(std::initializer_list<P> a = { pos(), pos(), sl() }) { return a.begin()[2]; }
CE P dr7(Ag1 a = {}) { return a.a[1]; }
CE P dr8(P p = dr1()) { return p; }
P f_Ag1() { CE Ag1 v = Ag1{}; return v.a[2]; }
P f_Ag1_id() { CE Ag1 v = ID( Ag1{}  ); return v.a[2]; }
P f_Ag2() { CE Ag2 v = Ag2{}; return v.a[1][1]; }
P f_Ag2_id() { CE Ag2 v = ID( Ag2{}  ); return v.a[1][1]; }
P f_Ag3() { CE Ag3 v = Ag3{}; return v.a[1].p[2]; }
P f_Ag3_id() { CE Ag3 v = ID( Ag3{}  ); return v.a[1].p[2]; }
P f_Ag4() { CE Ag4 v = Ag4{}; return v.a[2]; }
P f_Ag4_id() { CE Ag4 v = ID( Ag4{}  ); return v.a[2]; }
P f_Ag5() { CE Ag5 v = Ag5{}; return v.a.b; }
P f_Ag5_id() { CE Ag5 v = ID( Ag5{}  ); return v.a.b; }
P f_Ag6() { CE Ag6 v = Ag6{}; return v.a[1].b; }
P f_Ag6_id() { CE Ag6 v = ID( Ag6{}  ); return v.a[1].b; }
P f_Ag7() { CE Ag7 v = Ag7{}; return v.a.p[2]; }
P f_Ag7_id() { CE Ag7 v = ID( Ag7{}  ); return v.a.p[2]; }
P f_Ag8() { CE Ag8 v = Ag8{}; return v.x.a[1]; }
P f_Ag8_id() { CE Ag8 v = ID( Ag8{}  ); return v.x.a[1]; }
P f_Ag9() { CE Ag9 v = Ag9{}; return v.a[1]; }
P f_Ag9_id() { CE Ag9 v = ID( Ag9{}  ); return v.a[1]; }
P f_Ag8y() { CE Ag8 v = ID( Ag8{}  ); return v.y.a[1]; }
P f_Ag8z() { CE Ag8 v = ID( Ag8{}  ); return v.z[1].a[1]; }
P f_Co1() { CE Co1 v = ID( Co1()  ); return v.a[2]; }
P f_Co1i() { CE Co1 v = ID( Co1(1)  ); return v.a[1]; }
P f_Co2() { CE Co2 v = ID( Co2()  ); return v.a[2]; }
P f_Co3() { CE Co3 v = ID( Co3()  ); return v.x.a[0]; }
P f_dr1() { CE P v = dr1(); return v; }
P f_dr1_id() { CE P v = ID( dr1()  ); return v; }
P f_dr2() { CE P v = dr2(); return v; }
P f_dr2_id() { CE P v = ID( dr2()  ); return v; }
P f_dr3() { CE P v = dr3(); return v; }
P f_dr3_id() { CE P v = ID( dr3()  ); return v; }
P f_dr4() { CE P v = dr4(); return v; }
P f_dr4_id() { CE P v = ID( dr4()  ); return v; }
P f_dr5() { CE P v = dr5(); return v; }
P f_dr5_id() { CE P v = ID( dr5()  ); return v; }
P f_dr6() { CE P v = dr6(); return v; }
P f_dr6_id() { CE P v = ID( dr6()  ); return v; }
P f_dr7() { CE P v = dr7(); return v; }
P f_dr7_id() { CE P v = ID( dr7()  ); return v; }
P f_dr8() { CE P v = dr8(); return v; }
P f_dr8_id() { CE P v = ID( dr8()  ); return v; }
void run() {
  check("d1", f_d1());
  check("d2", f_d2());
  check("d3", f_d3());
  check("d4", f_d4());
  check("d5", f_d5());
  check("d6", f_d6());
  check("d1_id", f_d1_id());
  check("d2_id", f_d2_id());
  check("d3_id", f_d3_id());
  check("d4_id", f_d4_id());
  check("d5_id", f_d5_id());
  check("d6_id", f_d6_id());
  check("M1p", f_M1p());
  check("M1p_id", f_M1p_id());
  check("M2p", f_M2p());
  check("M1q", f_M1q());
  check("M1q_id", f_M1q_id());
  check("M2q", f_M2q());
  check("M1r", f_M1r());
  check("M1r_id", f_M1r_id());
  check("M2r", f_M2r());
  check("M1s", f_M1s());
  check("M1s_id", f_M1s_id());
  check("M2s", f_M2s());
  check("nt", f_nt());
  check("NT", f_NT());
  check("nv", f_nv());
  check("nv2", f_nv2());
  check("e1", f_e1());
  check("e2", f_e2());
  check("Der", f_Der());
  check("Der2", f_Der2());
  check("Der3", f_Der3());
  check("Der3_id", f_Der3_id());
  check("Der4", f_Der4());
  check("Der4_id", f_Der4_id());
  check("Der4p_id", f_Der4p_id());
  check("Der5", f_Der5());
  check("Mem", f_Mem());
  check("Mem2", f_Mem2());
  check("Mem2_id", f_Mem2_id());
  check("conv", f_conv());
  check("conv2", f_conv2());
  check("conv3", f_conv3());
  check("rconv", f_rconv());
  check("rconv2", f_rconv2());
  check("arr", f_arr());
  check("arr1", f_arr1());
  check("range", f_range());
  check("range2", f_range2());
  check("range3", f_range3());
  check("arrbound", f_arrbound());
  check("align", f_align());
  check("noexc", f_noexc());
  check("cond", f_cond());
  check("comma", f_comma());
  check("stmtnv", f_stmtnv());
  check("ctad", f_ctad());
  check("newx", f_newx());
  check("newy", f_newy());
  check("decl", f_decl());
  check("decl2", f_decl2());
  check("decl3", f_decl3());
  check("decl4", f_decl4());
  check("statl", f_statl());
  check("gb", f_gb());
  check("thr", f_thr());
  check("cap", f_cap());
  check("uniq", f_uniq());
  check("arrnew", f_arrnew());
  check("arrdef", f_arrdef());
  check("sp1", f_sp1());
  check("sp2", f_sp2());
  check("sp3", f_sp3());
  check("sp4", f_sp4());
  check("sp5", f_sp5());
  check("Ag1", f_Ag1());
  check("Ag1_id", f_Ag1_id());
  check("Ag2", f_Ag2());
  check("Ag2_id", f_Ag2_id());
  check("Ag3", f_Ag3());
  check("Ag3_id", f_Ag3_id());
  check("Ag4", f_Ag4());
  check("Ag4_id", f_Ag4_id());
  check("Ag5", f_Ag5());
  check("Ag5_id", f_Ag5_id());
  check("Ag6", f_Ag6());
  check("Ag6_id", f_Ag6_id());
  check("Ag7", f_Ag7());
  check("Ag7_id", f_Ag7_id());
  check("Ag8", f_Ag8());
  check("Ag8_id", f_Ag8_id());
  check("Ag9", f_Ag9());
  check("Ag9_id", f_Ag9_id());
  check("Ag8y", f_Ag8y());
  check("Ag8z", f_Ag8z());
  check("Co1", f_Co1());
  check("Co1i", f_Co1i());
  check("Co2", f_Co2());
  check("Co3", f_Co3());
  check("dr1", f_dr1());
  check("dr1_id", f_dr1_id());
  check("dr2", f_dr2());
  check("dr2_id", f_dr2_id());
  check("dr3", f_dr3());
  check("dr3_id", f_dr3_id());
  check("dr4", f_dr4());
  check("dr4_id", f_dr4_id());
  check("dr5", f_dr5());
  check("dr5_id", f_dr5_id());
  check("dr6", f_dr6());
  check("dr6_id", f_dr6_id());
  check("dr7", f_dr7());
  check("dr7_id", f_dr7_id());
  check("dr8", f_dr8());
  check("dr8_id", f_dr8_id());
}
#undef ID
