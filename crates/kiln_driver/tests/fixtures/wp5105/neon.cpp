#include "common.h"
// AArch64 NEON permits vectors of 64 and 128 bits.
typedef int Neon __attribute__((neon_vector_type(sizeof(Q) / 2)));
ROW(L19, 16, 8, sizeof(Neon));
