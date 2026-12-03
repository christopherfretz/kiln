import m;
int u1() {
  int r = 0;
  O<long>::I<int> a; r += a.k() + a.ki() + a.si + a.sc + a.vf() + a.tm<int>();
  O<long>::I<int>::J<double> j; r += j.nk() + j.jv() + j.js;
  O<long> ol; r += ol.mt<int>() + ol.mt<long>() + ol.mt<short>() + Q<long>::v<int> + *&Q<long>::iv<int>;
  O<unsigned>::I<int> u; r += u.k() + u.ki() + u.vf() + u.si + u.tm<int>();
  O<unsigned>::I<int>::J<double> uj; r += uj.nk() + uj.jv() + uj.js;
  O<unsigned> ou; r += ou.mt<int>() + ou.mt<short>() + *&Q<unsigned>::iv<int>;
  O<char>::I<short> c; r += c.k() + c.vf() + c.ool();
  O<char> oc; r += oc.mt<char>() + oc.mt<int>();
  A x; A::MC<int> amc; A::MC<long> aml; r += x.mt<int>() + x.mt<long>() + amc.f() + amc.g() + aml.f();
  return r;
}
