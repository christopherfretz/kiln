// [conv.fpint]/1 (WP-4978): -Wliteral-conversion value-change warnings
// name the target through clang's QualType::getUnqualifiedType() —
// peeling qualifier-carrying sugar (typedefs, aliases, decltype,
// __typeof__) until qualifiers disappear while keeping unqualified
// sugar — whereas out-of-range -Wliteral-conversion and the other
// implicit-conversion warnings (-Wconstant-conversion,
// -Wimplicit-int-float-conversion, -Wimplicit-const-int-float-conversion,
// -Wnull-conversion) keep qualifiers and sugar, including through
// reference-binding temporaries and ext-vector splats.
//@ strict-diags
//@ args: -Wimplicit-int-float-conversion
//@ diag: 128:10 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 177:9 note "in instantiation of function template specialization 'tf<const int>' requested here"
//@ diag: 128:10 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 178:9 note "in instantiation of function template specialization 'tf<int>' requested here"
//@ diag: 133:22 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 134:28 warning "implicit conversion from 'double' to 'I' (aka 'int') changes value from 1.5 to 1"
//@ diag: 137:18 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 138:10 warning "implicit conversion from 'double' to 'I' (aka 'int') changes value from 1.5 to 1"
//@ diag: 139:11 warning "implicit conversion from 'double' to 'int' changes value from 2.5 to 2"
//@ diag: 140:11 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 141:12 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 142:12 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 143:12 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 144:16 warning "implicit conversion from 'double' to 'I' (aka 'int') changes value from 1.5 to 1"
//@ diag: 145:12 warning "implicit conversion from 'double' to 'I' (aka 'int') changes value from 1.5 to 1"
//@ diag: 146:14 warning "implicit conversion from 'double' to 'I2' (aka 'int') changes value from 1.5 to 1"
//@ diag: 147:16 warning "implicit conversion from 'double' to 'I2' (aka 'int') changes value from 1.5 to 1"
//@ diag: 148:14 warning "implicit conversion from 'double' to 'I' (aka 'int') changes value from 1.5 to 1"
//@ diag: 149:21 warning "implicit conversion from 'double' to 'decltype(0)' (aka 'int') changes value from 3.5 to 3"
//@ diag: 150:25 warning "implicit conversion from 'double' to 'int' changes value from 2.5 to 2"
//@ diag: 151:26 warning "implicit conversion from 'double' to 'decltype(St::nv)' (aka 'int') changes value from 1.5 to 1"
//@ diag: 152:26 warning "implicit conversion from 'double' to 'I' (aka 'int') changes value from 1.5 to 1"
//@ diag: 153:20 warning "implicit conversion from 'double' to 'Alias<int>' (aka 'int') changes value from 1.5 to 1"
//@ diag: 154:26 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 155:21 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 156:25 warning "implicit conversion from 'double' to 'Wrap<int>::type' (aka 'int') changes value from 1.5 to 1"
//@ diag: 157:31 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 158:26 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 159:24 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 160:23 warning "implicit conversion from 'double' to 'typeof (0)' (aka 'int') changes value from 1.5 to 1"
//@ diag: 161:29 warning "implicit conversion from 'double' to 'typeof (0)' (aka 'int') changes value from 1.5 to 1"
//@ diag: 163:24 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 165:13 warning "implicit conversion from 'double' to 'typeof (0)' (aka 'int') changes value from 1.5 to 1"
//@ diag: 166:19 warning "implicit conversion from 'double' to 'bool' changes value from 0.5 to true"
//@ diag: 167:11 warning "implicit conversion from 'double' to 'bool' changes value from 0.5 to true"
//@ diag: 168:10 warning "implicit conversion from 'double' to 'B' (aka 'bool') changes value from 0.5 to true"
//@ diag: 169:25 warning "implicit conversion from 'double' to 'bool' changes value from 0.5 to true"
//@ diag: 170:18 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 171:19 warning "implicit conversion from 'double' to 'I' (aka 'int') changes value from 1.5 to 1"
//@ diag: 172:19 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 173:12 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 174:17 warning "implicit conversion from 'double' to 'I' (aka 'int') changes value from 1.5 to 1"
//@ diag: 175:13 warning "implicit conversion from 'double' to 'int' changes value from 1.5 to 1"
//@ diag: 176:14 warning "implicit conversion from 'double' to 'I' (aka 'int') changes value from 1.5 to 1"
//@ diag: 188:18 warning "implicit conversion of out of range value from 'double' to 'const int' is undefined"
//@ diag: 189:11 warning "implicit conversion of out of range value from 'double' to 'CI' (aka 'const int') is undefined"
//@ diag: 190:16 warning "implicit conversion of out of range value from 'double' to 'const I' (aka 'const int') is undefined"
//@ diag: 191:12 warning "implicit conversion of out of range value from 'double' to 'C_I' (aka 'const int') is undefined"
//@ diag: 192:24 warning "implicit conversion of out of range value from 'double' to 'decltype(St::v)' (aka 'const int') is undefined"
//@ diag: 193:18 warning "implicit conversion of out of range value from 'double' to 'const I' (aka 'const int') is undefined"
//@ diag: 194:13 warning "implicit conversion of out of range value from 'double' to 'CI' (aka 'const int') is undefined"
//@ diag: 199:11 warning "implicit conversion from 'int' to 'CS' (aka 'const short') changes value from 100000 to -31072"
//@ diag: 200:25 warning "implicit conversion from 'int' to 'decltype(St::sv)' (aka 'const short') changes value from 100000 to -31072"
//@ diag: 201:18 warning "implicit conversion from 'int' to 'const S' (aka 'const short') changes value from 100000 to -31072"
//@ diag: 202:13 warning "implicit conversion from 'int' to 'CS' (aka 'const short') changes value from 100000 to -31072"
//@ diag: 204:11 warning "implicit conversion from 'long long' to 'CF' (aka 'const float') may lose precision"
//@ diag: 205:25 warning "implicit conversion from 'long long' to 'decltype(St::fv)' (aka 'const float') may lose precision"
//@ diag: 206:18 warning "implicit conversion from 'long long' to 'const F' (aka 'const float') may lose precision"
//@ diag: 207:13 warning "implicit conversion from 'long long' to 'CF' (aka 'const float') may lose precision"
//@ diag: 209:12 warning "implicit conversion from 'int' to 'CF' (aka 'const float') changes value from 100000001 to 1.0E+8"
//@ diag: 210:26 warning "implicit conversion from 'int' to 'decltype(St::fv)' (aka 'const float') changes value from 100000001 to 1.0E+8"
//@ diag: 211:19 warning "implicit conversion from 'int' to 'const F' (aka 'const float') changes value from 100000001 to 1.0E+8"
//@ diag: 212:14 warning "implicit conversion from 'int' to 'CF' (aka 'const float') changes value from 100000001 to 1.0E+8"
//@ diag: 214:11 warning "implicit conversion of NULL constant to 'CI' (aka 'const int')"
//@ diag: 215:24 warning "implicit conversion of NULL constant to 'decltype(St::v)' (aka 'const int')"
//@ diag: 216:18 warning "implicit conversion of NULL constant to 'const I' (aka 'const int')"
//@ diag: 217:13 warning "implicit conversion of NULL constant to 'CI' (aka 'const int')"
//@ diag: 233:13 warning "implicit conversion from 'double' to 'v4i' (vector of 4 'int' values) changes value from 1.5 to 1"
//@ diag: 234:18 warning "implicit conversion from 'double' to 'v4i' (vector of 4 'int' values) changes value from 1.5 to 1"
//@ diag: 235:18 warning "implicit conversion of out of range value from 'double' to 'const v2s' (vector of 2 'short' values) is undefined"
//@ diag: 236:13 warning "implicit conversion of out of range value from 'double' to 'cv2s' (aka 'const v2s') is undefined"
//@ diag: 237:13 warning "implicit conversion from 'long long' to 'cv4f' (aka 'const v4f') may lose precision"
//@ diag: 238:13 warning "implicit conversion from 'int' to 'cv4f' (aka 'const v4f') changes value from 100000001 to 1.0E+8"
using I = int;
using I2 = I;
using CI = const int;
using VI = volatile int;
using CVI = const volatile int;
typedef const int TCI;
using CI2 = CI;
using C_I = const I;
using C_I2 = const I2;
using C_I2_a = C_I2;
using V_I = volatile I;
using CV_I = const V_I;

using B = bool;
using CB = const bool;
using S = short;
using CS = const short;
using F = float;
using CF = const float;

struct St {
  static constexpr int v = 0;
  static constexpr I iv = 0;
  static constexpr bool bv = false;
  static constexpr short sv = 0;
  static constexpr float fv = 0.0f;
  static int nv;
};

template <class T>
using Alias = T;

template <class T>
using CAlias = const T;

template <class T>
struct Wrap {
  using type = T;
  using ctype = const T;
};

template <class T>
T tf() {
  return 1.5;
}

void callee_ci(CI);
void callee_c_i(const I);
CI ret_ci() { return 1.5; }
const I ret_c_i() { return 1.5; }

void literal_value_change(bool cond) {
  const int a1 = 1.5;
  I a2 = 1.5;
  CI a3 = 2.5;
  VI a4 = 1.5;
  CVI a5 = 1.5;
  TCI a6 = 1.5;
  CI2 a7 = 1.5;
  const I a8 = 1.5;
  C_I a9 = 1.5;
  C_I2 a10 = 1.5;
  C_I2_a a11 = 1.5;
  CV_I a12 = 1.5;
  decltype(0) a13 = 3.5;
  decltype(St::v) a14 = 2.5;
  decltype(St::nv) a15 = 1.5;
  decltype(St::iv) a16 = 1.5;
  Alias<int> a17 = 1.5;
  Alias<const int> a18 = 1.5;
  CAlias<int> a19 = 1.5;
  Wrap<int>::type a20 = 1.5;
  Wrap<const int>::type a21 = 1.5;
  Wrap<int>::ctype a22 = 1.5;
  Wrap<CI>::type a23 = 1.5;
  __typeof__(0) a24 = 1.5;
  const __typeof__(0) a25 = 1.5;
  const int ci = 0;
  __typeof__(ci) a26 = 1.5;
  using C_T = const __typeof__(0);
  C_T a27 = 1.5;
  const bool b1 = 0.5;
  CB b2 = 0.5;
  B b3 = 0.5;
  decltype(St::bv) b4 = 0.5;
  CI c1 = cond ? 1.5 : 2;
  C_I c2 = cond ? 1.5 : 2;
  const int &r1 = 1.5;
  CI &r2 = 1.5;
  const I &r3 = 1.5;
  callee_ci(1.5);
  callee_c_i(1.5);
  (void)tf<CI>();
  (void)tf<I>();
  (void)a1; (void)a2; (void)a3; (void)a4; (void)a5; (void)a6; (void)a7;
  (void)a8; (void)a9; (void)a10; (void)a11; (void)a12; (void)a13; (void)a14;
  (void)a15; (void)a16; (void)a17; (void)a18; (void)a19; (void)a20; (void)a21;
  (void)a22; (void)a23; (void)a24; (void)a25; (void)a26; (void)a27;
  (void)b1; (void)b2; (void)b3; (void)b4; (void)c1; (void)c2;
  (void)r1; (void)r2; (void)r3;
}

void literal_out_of_range() {
  const int o1 = 1e40;
  CI o2 = 1e40;
  const I o3 = 1e40;
  C_I o4 = 1e40;
  decltype(St::v) o5 = 1e40;
  const I &ro1 = 1e40;
  CI &ro2 = 1e40;
  (void)o1; (void)o2; (void)o3; (void)o4; (void)o5; (void)ro1; (void)ro2;
}

void other_impcast_warnings(long long x) {
  CS s1 = 100000;
  decltype(St::sv) s2 = 100000;
  const S &rs1 = 100000;
  CS &rs2 = 100000;

  CF f1 = x;
  decltype(St::fv) f2 = x;
  const F &rf1 = x;
  CF &rf2 = x;

  CF fc1 = 100000001;
  decltype(St::fv) fc2 = 100000001;
  const F &rfc1 = 100000001;
  CF &rfc2 = 100000001;

  CI n1 = __null;
  decltype(St::v) n2 = __null;
  const I &rn1 = __null;
  CI &rn2 = __null;

  (void)s1; (void)s2; (void)rs1; (void)rs2;
  (void)f1; (void)f2; (void)rf1; (void)rf2;
  (void)fc1; (void)fc2; (void)rfc1; (void)rfc2;
  (void)n1; (void)n2; (void)rn1; (void)rn2;
}

typedef int v4i __attribute__((ext_vector_type(4)));
typedef const v4i cv4i;
typedef short v2s __attribute__((ext_vector_type(2)));
typedef const v2s cv2s;
typedef float v4f __attribute__((ext_vector_type(4)));
typedef const v4f cv4f;

void vector_splats(long long x) {
  cv4i v1 = 1.5;
  const v4i v2 = 1.5;
  const v2s v3 = 1e20;
  cv2s v4 = 1e20;
  cv4f v5 = x;
  cv4f v6 = 100000001;
  (void)v1; (void)v2; (void)v3; (void)v4; (void)v5; (void)v6;
}
