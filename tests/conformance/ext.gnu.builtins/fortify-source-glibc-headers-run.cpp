// The C library's headers with `-O2 -D_FORTIFY_SOURCE=3`: glibc 2.40 and
// later declare the fortified functions with clang's `diagnose_if`,
// passing the message in parentheses (`__diagnose_if__((c), (msg),
// "warning")`, a macro that expands to a string literal), which is a
// string-literal attribute argument (spec/parse.md §6.2 "String-literal
// arguments", WP-3844); the fortified wrappers then run. Host-native: no
// pinned target. Verified against clang 19.
//@ expect: run
//@ args: -O2 -D_FORTIFY_SOURCE=3
//@ stdout: hello world|11|5|3|abc|42
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

int main(int argc, char **) {
  char a[32];
  char b[32];
  strcpy(a, "hello");
  strcat(a, " world");
  memcpy(b, a, strlen(a) + 1);
  memset(a, 0, sizeof a);
  wchar_t w[8];
  wmemcpy(w, L"wide!", 6);
  char n[8];
  snprintf(n, sizeof n, "%d", 40 + argc + 1);
  char s[4];
  strncpy(s, "abcdef", 3);
  s[3] = 0;
  printf("%s|%zu|%zu|%zu|%s|%d\n", b, strlen(b), wcslen(w), strlen(s), s, atoi(n));
  return 0;
}
