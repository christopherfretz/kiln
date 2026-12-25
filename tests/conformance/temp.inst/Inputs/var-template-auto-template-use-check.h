// The including half of var-template-auto-template-use.h: what starts.
extern "C" int printf(const char *, ...);
int main() {
  for (int i = 0; i < 128; ++i)
    if (starts[i]) printf("%d%s ", i, starts[i] == 1 ? "" : "!");
  printf(".\n");
}
