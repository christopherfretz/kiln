// `id` of `use` for each closure type of nothrow-trait-put-back-names-run.cpp.
extern "C" int printf(const char *, ...);
extern int j __asm__("_ZZ3useIN4InitI5LaterEUlcE_EEiT_iE2id");
extern int k __asm__("_ZZ3useIN4InitI5LaterEUlvE_EEiT_iE2id");
extern int m __asm__("_ZZ3useIN4InitI5LaterEUlvE0_EEiT_iE2id");
extern int s __asm__("_ZZ3useIZN4SpecI5LaterEC1EvEUlvE0_EiT_iE2id");
extern int t __asm__("_ZZ3useIZN4SpecI5LaterEC1EiEUllE0_EiT_iE2id");
void print() { printf("%d %d %d %d %d\n", j, k, m, s, t); }
