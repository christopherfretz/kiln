// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <random>
template class std::mersenne_twister_engine<unsigned, 32, 624, 397, 31, 0x9908b0df, 11, 0xffffffff,
                                            7, 0x9d2c5680, 15, 0xefc60000, 18, 1812433253>;
template class std::independent_bits_engine<std::mt19937_64, 20, unsigned>;
template class std::linear_congruential_engine<unsigned, 48271, 0, 2147483647>;
template class std::subtract_with_carry_engine<unsigned, 24, 10, 24>;
template class std::discard_block_engine<std::ranlux48_base, 389, 11>;
template class std::shuffle_order_engine<std::minstd_rand0, 256>;
template class std::uniform_int_distribution<int>;
template class std::geometric_distribution<int>;
template class std::negative_binomial_distribution<int>;
template class std::poisson_distribution<int>;
template class std::binomial_distribution<int>;
template class std::discrete_distribution<int>;
template class std::uniform_real_distribution<double>;
template class std::normal_distribution<double>;
template class std::lognormal_distribution<double>;
template class std::gamma_distribution<double>;
template class std::chi_squared_distribution<double>;
template class std::cauchy_distribution<double>;
template class std::fisher_f_distribution<double>;
template class std::student_t_distribution<double>;
template class std::exponential_distribution<double>;
template class std::weibull_distribution<double>;
template class std::extreme_value_distribution<double>;
template class std::piecewise_constant_distribution<double>;
template class std::piecewise_linear_distribution<double>;
int main() { puts("ok"); }
