// [over.match.oper]/2, [expr.ass]/1 (P0145R3): overloaded assignment and
// compound-assignment operators evaluate RHS before LHS in codegen (member,
// non-member, explicit-object-parameter, virtual, trivial, by-value, sret),
// while `<<`, `>>`, `[]`, `->*`, `,` and explicit `.operator=` / `operator+=`
// calls evaluate LHS before RHS (WP-3969). Compared with clang 19 and 22 on
// both aarch64 and x86_64.

struct S {
  int v;
  S& operator=(const S& o);
  S& operator+=(int x);
  S& operator-=(int x);
  S& operator<<=(int x);
  int operator<<(int x);
  int operator>>(int x);
  int operator[](int x);
  int operator->*(int x);
  int operator,(int x);
};

struct ByVal {
  int v;
  ByVal& operator=(ByVal o);
};

struct Big {
  int a[8];
  ~Big();
  Big& operator=(Big o);
};

struct RetVal {
  int a[8];
  RetVal operator=(const RetVal& o);
};

struct Virt {
  int v;
  virtual Virt& operator=(const Virt& o);
  virtual Virt& operator+=(int x);
};

struct Triv {
  int v;
};

struct Rval {
  int v;
  Rval& operator=(Rval&& o);
};

struct Deducing {
  int v;
  Deducing& operator=(this Deducing& self, const Deducing& o);
  Deducing& operator+=(this Deducing& self, int x);
};

struct N {
  int v;
};
N& operator+=(N& a, int x);
N& operator-=(N& a, int x);
N& operator*=(N& a, int x);
N& operator/=(N& a, int x);
N& operator%=(N& a, int x);
N& operator^=(N& a, int x);
N& operator&=(N& a, int x);
N& operator|=(N& a, int x);
N& operator<<=(N& a, int x);
N& operator>>=(N& a, int x);
N& operator+=(N& a, Big b);
int operator+=(Big lhs, Big rhs);
int operator<<(N& a, int x);
int operator>>(N& a, int x);
int operator->*(N& a, int x);
int operator,(N& a, int x);

int get_idx();
int get_rhs();
S get_s();
ByVal get_bv();
Big get_big();
RetVal get_rv();
Virt get_virt();
Triv get_triv();
Rval get_rval();
Deducing get_ded();

void test_m_assign(S* a) { a[get_idx()] = get_s(); }
void test_m_assign_byval(ByVal* a) { a[get_idx()] = get_bv(); }
void test_m_assign_big_byval(Big* a) { a[get_idx()] = get_big(); }
RetVal test_m_assign_sret(RetVal* a) { return a[get_idx()] = get_rv(); }
void test_m_assign_virt(Virt* a) { a[get_idx()] = get_virt(); }
void test_m_pluseq_virt(Virt* a) { a[get_idx()] += get_rhs(); }
void test_m_assign_triv(Triv* a) { a[get_idx()] = get_triv(); }
void test_m_assign_rval(Rval* a) { a[get_idx()] = get_rval(); }
void test_m_compound(S* a) {
  a[get_idx()] += get_rhs();
  a[get_idx()] -= get_rhs();
  a[get_idx()] <<= get_rhs();
}
void test_deducing_assign(Deducing* a) { a[get_idx()] = get_ded(); }
void test_deducing_pluseq(Deducing* a) { a[get_idx()] += get_rhs(); }
void test_n_compound(N* a) {
  a[get_idx()] += get_rhs();
  a[get_idx()] -= get_rhs();
  a[get_idx()] *= get_rhs();
  a[get_idx()] /= get_rhs();
  a[get_idx()] %= get_rhs();
  a[get_idx()] ^= get_rhs();
  a[get_idx()] &= get_rhs();
  a[get_idx()] |= get_rhs();
  a[get_idx()] <<= get_rhs();
  a[get_idx()] >>= get_rhs();
}
void test_n_compound_byval(N* a) { a[get_idx()] += get_big(); }
int test_n_compound_two_byval(Big* a) { return a[get_idx()] += get_big(); }
int test_ltr(S* s, N* n) {
  int r = 0;
  r += s[get_idx()] << get_rhs();
  r += s[get_idx()] >> get_rhs();
  r += s[get_idx()][get_rhs()];
  r += s[get_idx()] ->* get_rhs();
  r += (s[get_idx()], get_rhs());
  r += n[get_idx()] << get_rhs();
  r += n[get_idx()] >> get_rhs();
  r += n[get_idx()] ->* get_rhs();
  r += (n[get_idx()], get_rhs());
  return r;
}
void test_explicit_calls(S* s, N* n) {
  s[get_idx()].operator=(get_s());
  operator+=(n[get_idx()], get_rhs());
}
