// Package calc is the checks' library.
package calc

import "errors"

// ErrDivByZero is Div's error for a zero divisor.
var ErrDivByZero = errors.New("division by zero")

// Add returns a+b.
func Add(a, b int) int { return a + b }

// Div returns a/b, or ErrDivByZero.
func Div(a, b int) (int, error) {
	if b == 0 {
		return 0, ErrDivByZero
	}
	return a / b, nil
}

// Fib returns the n-th Fibonacci number.
func Fib(n int) int {
	if n < 2 {
		return n
	}
	return Fib(n-1) + Fib(n-2)
}
