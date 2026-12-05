#include "inline-var-template-param.h"

int tu2_call() { return lam2<3>(lam<3>); }
const void *tu2_lam_addr() { return &lam<3>; }
const void *tu2_lam2_addr() { return &lam2<3>; }
int tu2_k_lam() { return k_addr_tag<decltype(lam<3>)>(); }
int tu2_k_lam2() { return k_addr_tag<decltype(lam2<3>)>(); }
