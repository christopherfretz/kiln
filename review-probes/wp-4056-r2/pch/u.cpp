int use2() {
  int r = hpre();
  O<long>::I<int> a; r += a.k() + a.ki() + a.si + a.sc + a.vf() + a.tm<int>();
  O<short>::I<int> b; r += b.k() + b.vf();
  O<long> ol; r += ol.mt<int>() + ol.mt<long>() + O<short>().mt<int>() + Q<long>::v<int> + Q<long>::iv<int> + *&Q<long>::niv<int>;
  V<short>::I<int>::N n; r += n.f();
  return r;
}
