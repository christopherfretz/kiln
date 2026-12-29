struct S {
  unsigned long a = 0, b = 0;
};
void u(S &s) {
  [&](auto) { s = S(); }(1);
}
