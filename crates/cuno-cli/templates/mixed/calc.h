#ifndef CALC_H
#define CALC_H

/* add is compiled as C and called from C++ (src/main.cpp): extern "C"
 * keeps C++ from mangling its name, so the two sides link. */
#ifdef __cplusplus
extern "C" {
#endif

int add(int a, int b);

#ifdef __cplusplus
}
#endif

#endif
