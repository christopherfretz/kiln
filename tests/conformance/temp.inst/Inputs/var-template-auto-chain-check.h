// The including half of var-template-auto-chain.h.
int main() {
  const int pairs[] = {q1(), q2(), q3(), q4(), q5(), q6(), q7(), q8(), q9(), q10(), q11(), q12(), q13(), q14()};
  for (int i = 0; i < 14; ++i)
    if (pairs[i] != i + 1) return i + 1;
  if (chain() != 3 || mixed() != 4 || recursion() != 10 || twice() != 52) return 20;
  if (m1() != 8 || m2() != 10 || m3() != 7 || m4() != 10) return 21;
  if (named() != 5 || lambda() != 4 || default_argument() != 4) return 22;
  if (object() != 6 || N::space() != 5 || specialized() != 21) return 23;
  if (arguments() != 7 || bounds() != 18 || pointer() != 19) return 24;
  return 0;
}
