// [over.match.oper]/2, [expr.ass]/1 (P0145R3): overloaded operators invoked in
// operator notation preserve the built-in operator's operand sequencing in both
// constant evaluation and runtime execution:
// - `=` and all compound assignments (`+=`..`>>=`) sequence RHS before LHS
//   (member, non-member, explicit-object-parameter, virtual, trivial, by-val,
//   const-ref, rvalue-ref, sret).
// - `<<`, `>>`, `[]`, `->*`, `,`, `&&`, `||` sequence LHS before RHS.
// - Explicit `.operator=(...)` and `operator+=(...)` calls are normal calls
//   and sequence LHS before RHS.
// WP-3969.
//@ expect: run
//@ args: -Wno-unsequenced

struct Log {
  int steps[16]{};
  int n = 0;
  constexpr void push(int x) { steps[n++] = x; }
};

struct Val {
  int v;
  Log* log;
  constexpr Val(int x, Log* l) : v(x), log(l) { log->push(10 + x); }
  constexpr Val(const Val& o) : v(o.v), log(o.log) { log->push(20 + v); }
  constexpr ~Val() {
    if (log) log->push(30 + v);
  }
};

struct S {
  int v = 0;
  constexpr S& operator=(const S& o) {
    v = o.v;
    return *this;
  }
  constexpr S& operator+=(int x) {
    v += x;
    return *this;
  }
  constexpr S& operator-=(int x) {
    v -= x;
    return *this;
  }
  constexpr S& operator*=(int x) {
    v *= x;
    return *this;
  }
  constexpr S& operator/=(int x) {
    v /= x;
    return *this;
  }
  constexpr S& operator%=(int x) {
    v %= x;
    return *this;
  }
  constexpr S& operator^=(int x) {
    v ^= x;
    return *this;
  }
  constexpr S& operator&=(int x) {
    v &= x;
    return *this;
  }
  constexpr S& operator|=(int x) {
    v |= x;
    return *this;
  }
  constexpr S& operator<<=(int x) {
    v <<= x;
    return *this;
  }
  constexpr S& operator>>=(int x) {
    v >>= x;
    return *this;
  }
  constexpr int operator<<(int x) const { return v * 10 + x; }
  constexpr int operator>>(int x) const { return v * 10 + x; }
  constexpr int operator[](int x) const { return v * 10 + x; }
  constexpr int operator[](int x, int y) const { return v * 100 + x * 10 + y; }
  constexpr int operator->*(int x) const { return v * 10 + x; }
  constexpr int operator,(int x) const { return v * 10 + x; }
  constexpr int operator&&(int x) const { return v * 10 + x; }
  constexpr int operator||(int x) const { return v * 10 + x; }
};

struct SByVal {
  int v = 0;
  Log* log = nullptr;
  constexpr SByVal& operator=(Val o) {
    log->push(40 + v);
    v = o.v;
    return *this;
  }
};

struct SRval {
  int v = 0;
  constexpr SRval& operator=(SRval&& o) {
    v = o.v;
    o.v = -1;
    return *this;
  }
};

struct STriv {
  int v = 0;
};

struct SRet {
  int a[8]{};
  constexpr SRet operator=(const SRet& o) {
    a[0] = o.a[0];
    return *this;
  }
};

struct SVirt {
  int v = 0;
  constexpr SVirt(int x = 0) : v(x) {}
  constexpr virtual SVirt& operator=(const SVirt& o) {
    v = o.v;
    return *this;
  }
  constexpr virtual SVirt& operator+=(int x) {
    v += x;
    return *this;
  }
};

struct SDeducing {
  int v = 0;
  constexpr SDeducing& operator=(this SDeducing& self, const SDeducing& o) {
    self.v = o.v;
    return self;
  }
  constexpr SDeducing& operator+=(this SDeducing& self, int x) {
    self.v += x;
    return self;
  }
};

struct N {
  int v = 0;
};
constexpr N& operator+=(N& a, int x) {
  a.v += x;
  return a;
}
constexpr N& operator-=(N& a, int x) {
  a.v -= x;
  return a;
}
constexpr N& operator*=(N& a, int x) {
  a.v *= x;
  return a;
}
constexpr N& operator/=(N& a, int x) {
  a.v /= x;
  return a;
}
constexpr N& operator%=(N& a, int x) {
  a.v %= x;
  return a;
}
constexpr N& operator^=(N& a, int x) {
  a.v ^= x;
  return a;
}
constexpr N& operator&=(N& a, int x) {
  a.v &= x;
  return a;
}
constexpr N& operator|=(N& a, int x) {
  a.v |= x;
  return a;
}
constexpr N& operator<<=(N& a, int x) {
  a.v <<= x;
  return a;
}
constexpr N& operator>>=(N& a, int x) {
  a.v >>= x;
  return a;
}
constexpr int operator<<(N a, int x) { return a.v * 10 + x; }
constexpr int operator>>(N a, int x) { return a.v * 10 + x; }
constexpr int operator->*(N a, int x) { return a.v * 10 + x; }
constexpr int operator,(N a, int x) { return a.v * 10 + x; }
constexpr int operator&&(N a, int x) { return a.v * 10 + x; }
constexpr int operator||(N a, int x) { return a.v * 10 + x; }

struct W {
  int id;
  Log* log;
  constexpr W(int x, Log* l) : id(x), log(l) { log->push(10 + id); }
  constexpr W(const W& o) : id(o.id), log(o.log) { log->push(20 + id); }
  constexpr ~W() {
    if (log) log->push(30 + id);
  }
};
constexpr int operator+=(W lhs, W rhs) {
  lhs.log->push(40 + lhs.id);
  return lhs.id * 10 + rhs.id;
}

constexpr int test_member_assign() {
  S a[2]{};
  int i = 0;
  a[i] = S{(i = 1, 7)};
  return a[1].v * 10 + a[0].v;
}

constexpr int test_explicit_member_assign() {
  S a[2]{};
  int i = 0;
  a[i].operator=(S{(i = 1, 7)});
  return a[1].v * 10 + a[0].v;
}

constexpr int test_member_byval() {
  Log log{};
  SByVal a[2] = {{1, &log}, {2, &log}};
  int i = 0;
  a[(log.push(99), i)] = Val((i = 1, 7), &log);
  if (a[0].v != 1 || a[1].v != 7) return -1;
  if (log.n != 4) return -2;
  return log.steps[0] * 1000000 + log.steps[1] * 10000 + log.steps[2] * 100 + log.steps[3];
}

constexpr int test_member_rval() {
  SRval a[2] = {{1}, {2}};
  int i = 0;
  a[i] = SRval{(i = 1, 7)};
  return a[1].v * 10 + a[0].v;
}

constexpr int test_member_trivial() {
  STriv a[2] = {{1}, {2}};
  int i = 0;
  a[i] = (i = 1, STriv{7});
  return a[1].v * 10 + a[0].v;
}

constexpr int test_member_sret() {
  SRet a[2]{};
  a[0].a[0] = 1;
  a[1].a[0] = 2;
  int i = 0;
  SRet r = (a[i] = SRet{{(i = 1, 7)}});
  return r.a[0] * 100 + a[1].a[0] * 10 + a[0].a[0];
}

constexpr int test_member_virtual() {
  SVirt a[2]{};
  a[0].v = 1;
  a[1].v = 2;
  int i = 0;
  SVirt* p = a;
  p[i] = SVirt{(i = 1, 7)};
  int r1 = a[1].v * 10 + a[0].v;
  i = 0;
  p[i] += (i = 1, 2);
  int r2 = a[1].v * 10 + a[0].v;
  return r1 * 100 + r2;
}

constexpr int test_deducing_this() {
  SDeducing a[2] = {{1}, {2}};
  int i = 0;
  a[i] = SDeducing{(i = 1, 7)};
  int r1 = a[1].v * 10 + a[0].v;
  i = 0;
  a[i] += (i = 1, 2);
  int r2 = a[1].v * 10 + a[0].v;
  return r1 * 100 + r2;
}

constexpr bool test_all_member_compound() {
  {
    S a[2] = {{1}, {2}};
    int i = 0;
    a[i] += (i = 1, 5);
    if (a[0].v != 1 || a[1].v != 7) return false;
  }
  {
    S a[2] = {{10}, {20}};
    int i = 0;
    a[i] -= (i = 1, 5);
    if (a[0].v != 10 || a[1].v != 15) return false;
  }
  {
    S a[2] = {{3}, {4}};
    int i = 0;
    a[i] *= (i = 1, 5);
    if (a[0].v != 3 || a[1].v != 20) return false;
  }
  {
    S a[2] = {{10}, {20}};
    int i = 0;
    a[i] /= (i = 1, 4);
    if (a[0].v != 10 || a[1].v != 5) return false;
  }
  {
    S a[2] = {{10}, {23}};
    int i = 0;
    a[i] %= (i = 1, 5);
    if (a[0].v != 10 || a[1].v != 3) return false;
  }
  {
    S a[2] = {{1}, {6}};
    int i = 0;
    a[i] ^= (i = 1, 3);
    if (a[0].v != 1 || a[1].v != 5) return false;
  }
  {
    S a[2] = {{7}, {6}};
    int i = 0;
    a[i] &= (i = 1, 3);
    if (a[0].v != 7 || a[1].v != 2) return false;
  }
  {
    S a[2] = {{1}, {4}};
    int i = 0;
    a[i] |= (i = 1, 2);
    if (a[0].v != 1 || a[1].v != 6) return false;
  }
  {
    S a[2] = {{1}, {3}};
    int i = 0;
    a[i] <<= (i = 1, 2);
    if (a[0].v != 1 || a[1].v != 12) return false;
  }
  {
    S a[2] = {{8}, {16}};
    int i = 0;
    a[i] >>= (i = 1, 2);
    if (a[0].v != 8 || a[1].v != 4) return false;
  }
  return true;
}

constexpr bool test_all_nonmember_compound() {
  {
    N a[2] = {{1}, {2}};
    int i = 0;
    a[i] += (i = 1, 5);
    if (a[0].v != 1 || a[1].v != 7) return false;
  }
  {
    N a[2] = {{1}, {2}};
    int i = 0;
    operator+=(a[i], (i = 1, 5));
    if (a[0].v != 6 || a[1].v != 2) return false;
  }
  {
    N a[2] = {{10}, {20}};
    int i = 0;
    a[i] -= (i = 1, 5);
    if (a[0].v != 10 || a[1].v != 15) return false;
  }
  {
    N a[2] = {{3}, {4}};
    int i = 0;
    a[i] *= (i = 1, 5);
    if (a[0].v != 3 || a[1].v != 20) return false;
  }
  {
    N a[2] = {{10}, {20}};
    int i = 0;
    a[i] /= (i = 1, 4);
    if (a[0].v != 10 || a[1].v != 5) return false;
  }
  {
    N a[2] = {{10}, {23}};
    int i = 0;
    a[i] %= (i = 1, 5);
    if (a[0].v != 10 || a[1].v != 3) return false;
  }
  {
    N a[2] = {{1}, {6}};
    int i = 0;
    a[i] ^= (i = 1, 3);
    if (a[0].v != 1 || a[1].v != 5) return false;
  }
  {
    N a[2] = {{7}, {6}};
    int i = 0;
    a[i] &= (i = 1, 3);
    if (a[0].v != 7 || a[1].v != 2) return false;
  }
  {
    N a[2] = {{1}, {4}};
    int i = 0;
    a[i] |= (i = 1, 2);
    if (a[0].v != 1 || a[1].v != 6) return false;
  }
  {
    N a[2] = {{1}, {3}};
    int i = 0;
    a[i] <<= (i = 1, 2);
    if (a[0].v != 1 || a[1].v != 12) return false;
  }
  {
    N a[2] = {{8}, {16}};
    int i = 0;
    a[i] >>= (i = 1, 2);
    if (a[0].v != 8 || a[1].v != 4) return false;
  }
  return true;
}

constexpr bool test_nonmember_two_byval() {
  Log log{};
  int res = 0;
  {
    W a[2] = {{1, &log}, {2, &log}};
    int i = 0;
    res = (a[i] += W((i = 1, 7), &log));
  }
  return res == 27 && log.n == 9 && log.steps[0] == 11 && log.steps[1] == 12
      && log.steps[2] == 17 && log.steps[3] == 22 && log.steps[4] == 42
      && log.steps[5] == 32 && log.steps[6] == 37 && log.steps[7] == 32
      && log.steps[8] == 31;
}

constexpr bool test_ltr_operators() {
  S ms[2] = {{1}, {2}};
  N ns[2] = {{1}, {2}};
  int i = 0;
  if ((ms[(i = 1, 0)] << i) != 11) return false;
  i = 0;
  if ((ms[(i = 1, 0)] >> i) != 11) return false;
  i = 0;
  if (ms[(i = 1, 0)][i] != 11) return false;
  i = 0;
  if (ms[(i = 1, 0)][i, 3] != 113) return false;
  i = 0;
  if ((ms[(i = 1, 0)] ->* i) != 11) return false;
  i = 0;
  if ((ms[(i = 1, 0)], i) != 11) return false;
  i = 0;
  if ((ms[(i = 1, 0)] && i) != 11) return false;
  i = 0;
  if ((ms[(i = 1, 0)] || i) != 11) return false;
  i = 0;
  if ((ns[(i = 1, 0)] << i) != 11) return false;
  i = 0;
  if ((ns[(i = 1, 0)] >> i) != 11) return false;
  i = 0;
  if ((ns[(i = 1, 0)] ->* i) != 11) return false;
  i = 0;
  if ((ns[(i = 1, 0)], i) != 11) return false;
  i = 0;
  if ((ns[(i = 1, 0)] && i) != 11) return false;
  i = 0;
  if ((ns[(i = 1, 0)] || i) != 11) return false;
  return true;
}

static_assert(test_member_assign() == 70);
static_assert(test_explicit_member_assign() == 7);
static_assert(test_member_byval() == 17994237);
static_assert(test_member_rval() == 71);
static_assert(test_member_trivial() == 71);
static_assert(test_member_sret() == 771);
static_assert(test_member_virtual() == 7191);
static_assert(test_deducing_this() == 7191);
static_assert(test_all_member_compound());
static_assert(test_all_nonmember_compound());
static_assert(test_nonmember_two_byval());
static_assert(test_ltr_operators());

int main() {
  if (test_member_assign() != 70) return 1;
  if (test_explicit_member_assign() != 7) return 2;
  if (test_member_byval() != 17994237) return 3;
  if (test_member_rval() != 71) return 4;
  if (test_member_trivial() != 71) return 5;
  if (test_member_sret() != 771) return 6;
  if (test_member_virtual() != 7191) return 7;
  if (test_deducing_this() != 7191) return 8;
  if (!test_all_member_compound()) return 9;
  if (!test_all_nonmember_compound()) return 10;
  if (!test_nonmember_two_byval()) return 11;
  if (!test_ltr_operators()) return 12;
  return 0;
}
