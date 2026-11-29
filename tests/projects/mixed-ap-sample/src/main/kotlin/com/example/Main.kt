package com.example

import com.example.dagger.DaggerGreetingComponent
import com.example.koin.KoinModule
import com.example.koin.Shouter
import org.koin.core.context.startKoin
import org.koin.core.context.stopKoin
import org.koin.ksp.generated.module

fun main() {
    val dagger = DaggerGreetingComponent.create()
    val koin = startKoin { modules(KoinModule().module) }
    val shouter = koin.koin.get<Shouter>()

    println("=== Mixed KAPT + KSP Sample ===")
    println(dagger.greeter().greet("World"))
    println(shouter.shout(dagger.greeter().greet("Kargo")))

    stopKoin()
}
