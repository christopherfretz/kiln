[[gnu::destructor]] static void balanced() { for (int i = 0; i < 100; ++i) if (made[i] != gone[i]) _Exit(50); }
int main() {
  if (body<int>() != 44 || argument<int>() != 48 || Member<int>().f() != 13 + 56) return 1;
  if (defaulted<int>() != 60 || plain_defaulted() != 64 || Plain().x != 68 || generic(1) != 72) return 2;
  if (both<int>() != 172 || here() != 172 || discards<int>() || unused_default(0) || Plain(1).x) return 3;
  for (int i = 0; i < 100; ++i) {
    int want = i == 13 ? 1 : (i > 10 && i < 19) || i == 21 || i == 22 ? 4 : 0;
    if (made[i] != want) return i;
  }
}
