// The static variables of ../p3-rebuilt-lambda-symbols-run.cpp, each under the
// name that test gives.
extern int returned_n __asm__("_ZZZ8returnedIiEivENKUlTyT_E_clIiEEPAszclLZS_IiEivEUlTL0__E_ELi0EE_cS0_E1n");
extern int parameter_n __asm__("_ZZZ9parameterIiEivENKUlTyT_PAszclLZS_IiEivEUlTL0__E_ELi0EE_cE_clIiEEDaS0_S4_E1n");
extern int body_n __asm__("_ZZZZ4bodyIiEivENKUlTyT_E_clIiEEDaS0_ENKUlS0_E0_clIiEEDaS0_E1n");
int returned_count() { return returned_n; }
int parameter_count() { return parameter_n; }
int body_count() { return body_n; }
