#include <stdio.h>
#include <stdint.h>
#include <inttypes.h>
int main(void) { uint64_t value = 42; printf("c-riscv64-ok:%" PRIu64 "\n", value); return value == 42 ? 0 : 1; }
