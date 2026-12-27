// `id` of `use` for each closure type of
// nothrow-trait-put-back-names-between-run.cpp.
extern "C" int printf(const char *, ...);
extern int a __asm__("_ZZ3useIN7BetweenI5LaterEUlvE_EEiT_iE2id");
extern int b __asm__("_ZZ3useIN7BetweenI5LaterEUlvE0_EEiT_iE2id");
extern int c __asm__("_ZZ3useIN7BetweenI5LaterEUlvE1_EEiT_iE2id");
extern int s __asm__("_ZZ3useIN4TypeI5LaterEUlvE0_EEiT_iE2id");
extern int t __asm__("_ZZ3useIN4TypeI5LaterEUlvE1_EEiT_iE2id");
void print() { printf("%d %d %d %d %d\n", a, b, c, s, t); }
