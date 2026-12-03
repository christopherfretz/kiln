int use() {
  int r = 0;
  O<long>::I<int> a; r += a.k() + a.ki() + a.si + a.sc + a.vf() + a.tm<int>();
  O<long>::I<int>::J<double> j; r += j.nk() + j.jv();
  O<long> ol; r += ol.mt<int>() + ol.mt<long>() + Q<long>::v<int> + Q<long>::iv<int> + *&Q<long>::niv<int>;
  return r;
}
