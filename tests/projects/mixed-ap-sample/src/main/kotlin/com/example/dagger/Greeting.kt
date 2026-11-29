package com.example.dagger

import dagger.Binds
import dagger.Component
import dagger.Module
import javax.inject.Inject
import javax.inject.Singleton

interface Greeter {
    fun greet(name: String): String
}

class PoliteGreeter @Inject constructor() : Greeter {
    override fun greet(name: String): String = "Hello, $name! (Dagger 2 via KAPT)"
}

@Module
abstract class GreetingModule {
    @Binds
    @Singleton
    abstract fun bindGreeter(impl: PoliteGreeter): Greeter
}

@Singleton
@Component(modules = [GreetingModule::class])
interface GreetingComponent {
    fun greeter(): Greeter
}
