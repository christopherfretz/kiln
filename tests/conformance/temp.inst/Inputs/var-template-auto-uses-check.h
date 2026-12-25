// The including half of var-template-auto-uses.h: what starts.
extern "C" int printf(const char *, ...);
int main() {
  for (int i = 0; i < 128; ++i)
    if (starts[i]) printf("%d%s ", i, starts[i] == 1 ? "" : "!");
  printf("| ");
  for (int i = 0; i < 128; ++i)
    if (inits[i]) printf("%d%s ", i, inits[i] == 1 ? "" : "!");
  printf(".\n");
}
