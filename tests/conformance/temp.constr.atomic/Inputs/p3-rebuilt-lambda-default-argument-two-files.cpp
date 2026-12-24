#include "p3-rebuilt-lambda-default-argument-two-files.h"
int other() {
  if (S<int>::fourth('a') != 9 || S<int>::fourth(1) != 8) return 1;
  if (S<int>::third('a') != 6 || S<int>::third(1) != 5) return 2;
  if (S<int>::second('a') != 7 || S<int>::second(1) != 7) return 3;
  if (S<int>::first('a') != 4 || S<int>::first(1) != 4) return 4;
  return 0;
}
