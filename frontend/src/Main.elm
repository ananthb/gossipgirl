module Main exposing (main)

{-| GossipGirl admin SPA entry point.
-}

import Api
import Browser
import Browser.Navigation as Nav
import Html exposing (Html, a, aside, button, div, h1, header, main_, nav, p, span, text)
import Html.Attributes exposing (class, disabled, href, type_)
import Html.Events exposing (onClick)
import Http
import Page.Dashboard
import Page.Digests
import Page.Inputs
import Page.Issues
import Page.Outputs
import Page.People
import Ports exposing (Theme)
import RemoteData exposing (WebData)
import Route exposing (Route)
import Types exposing (Bootstrap)
import Ui
import Url exposing (Url)


type alias Flags =
    { theme : String
    }


type alias Model =
    { key : Nav.Key
    , route : Route
    , theme : Theme
    , drawerOpen : Bool
    , bootstrap : WebData Bootstrap
    , authBusy : Bool
    , authError : Maybe String
    , inputsPage : Page.Inputs.Model
    , outputsPage : Page.Outputs.Model
    , issuesPage : Page.Issues.Model
    , digestsPage : Page.Digests.Model
    , peoplePage : Page.People.Model
    }


type Msg
    = LinkClicked Browser.UrlRequest
    | UrlChanged Url
    | GotBootstrap (Result Http.Error Bootstrap)
    | CycleTheme
    | ToggleDrawer
    | CloseDrawer
    | DevLogin
    | DevLoggedIn (Result Http.Error ())
    | Logout
    | LoggedOut (Result Http.Error ())
    | InputsMsg Page.Inputs.Msg
    | OutputsMsg Page.Outputs.Msg
    | IssuesMsg Page.Issues.Msg
    | DigestsMsg Page.Digests.Msg
    | PeopleMsg Page.People.Msg


main : Program Flags Model Msg
main =
    Browser.application
        { init = init
        , view = view
        , update = update
        , subscriptions = \_ -> Sub.none
        , onUrlChange = UrlChanged
        , onUrlRequest = LinkClicked
        }


init : Flags -> Url -> Nav.Key -> ( Model, Cmd Msg )
init flags url key =
    ( { key = key
      , route = Route.fromUrl url
      , theme = Ports.themeFromString flags.theme
      , drawerOpen = False
      , bootstrap = RemoteData.Loading
      , authBusy = False
      , authError = Nothing
      , inputsPage = Page.Inputs.init
      , outputsPage = Page.Outputs.init
      , issuesPage = Page.Issues.init
      , digestsPage = Page.Digests.init
      , peoplePage = Page.People.init
      }
    , Api.getBootstrap GotBootstrap
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        LinkClicked urlRequest ->
            case urlRequest of
                Browser.Internal url ->
                    if String.startsWith "/auth/" url.path then
                        ( model, Nav.load (Url.toString url) )

                    else
                        ( { model | drawerOpen = False }
                        , Nav.pushUrl model.key (Url.toString url)
                        )

                Browser.External urlStr ->
                    ( model, Nav.load urlStr )

        UrlChanged url ->
            let
                nextRoute =
                    Route.fromUrl url

                nextModel =
                    { model | route = nextRoute, drawerOpen = False }
            in
            case model.bootstrap of
                RemoteData.Success bs ->
                    if bs.authenticated then
                        loadForRoute bs nextRoute nextModel

                    else
                        ( nextModel, Cmd.none )

                _ ->
                    ( nextModel, Cmd.none )

        GotBootstrap result ->
            case result of
                Ok bs ->
                    let
                        updated =
                            { model
                                | bootstrap = RemoteData.Success bs
                                , authBusy = False
                                , authError = Nothing
                            }
                    in
                    if bs.authenticated then
                        loadForRoute bs updated.route updated

                    else
                        ( updated, Cmd.none )

                Err err ->
                    ( { model
                        | bootstrap = RemoteData.Failure err
                        , authBusy = False
                      }
                    , Cmd.none
                    )

        CycleTheme ->
            let
                next =
                    Ports.nextTheme model.theme
            in
            ( { model | theme = next }
            , Ports.setTheme next
            )

        ToggleDrawer ->
            ( { model | drawerOpen = not model.drawerOpen }, Cmd.none )

        CloseDrawer ->
            ( { model | drawerOpen = False }, Cmd.none )

        DevLogin ->
            ( { model | authBusy = True, authError = Nothing }
            , Api.devLogin DevLoggedIn
            )

        DevLoggedIn (Ok ()) ->
            ( { model | bootstrap = RemoteData.Loading }
            , Api.getBootstrap GotBootstrap
            )

        DevLoggedIn (Err err) ->
            ( { model | authBusy = False, authError = Just (Api.httpErrorToString err) }
            , Cmd.none
            )

        Logout ->
            ( { model | authBusy = True }
            , Api.logout LoggedOut
            )

        LoggedOut _ ->
            ( { model
                | authBusy = False
                , bootstrap = RemoteData.Loading
                , inputsPage = Page.Inputs.init
                , outputsPage = Page.Outputs.init
                , issuesPage = Page.Issues.init
                , digestsPage = Page.Digests.init
                , peoplePage = Page.People.init
              }
            , Api.getBootstrap GotBootstrap
            )

        InputsMsg subMsg ->
            let
                ( subModel, subCmd ) =
                    Page.Inputs.update subMsg model.inputsPage
            in
            ( { model | inputsPage = subModel }, Cmd.map InputsMsg subCmd )

        OutputsMsg subMsg ->
            let
                ( subModel, subCmd ) =
                    Page.Outputs.update subMsg model.outputsPage
            in
            ( { model | outputsPage = subModel }, Cmd.map OutputsMsg subCmd )

        IssuesMsg subMsg ->
            let
                ( subModel, subCmd ) =
                    Page.Issues.update subMsg model.issuesPage
            in
            ( { model | issuesPage = subModel }, Cmd.map IssuesMsg subCmd )

        DigestsMsg subMsg ->
            let
                ( subModel, subCmd ) =
                    Page.Digests.update subMsg model.digestsPage
            in
            ( { model | digestsPage = subModel }, Cmd.map DigestsMsg subCmd )

        PeopleMsg subMsg ->
            let
                ( subModel, subCmd ) =
                    Page.People.update subMsg model.peoplePage
            in
            ( { model | peoplePage = subModel }, Cmd.map PeopleMsg subCmd )


loadForRoute : Bootstrap -> Route -> Model -> ( Model, Cmd Msg )
loadForRoute bs route model =
    let
        isAdmin =
            bs.user |> Maybe.map .isAdmin |> Maybe.withDefault False
    in
    case route of
        Route.Dashboard ->
            let
                ( issuesModel, issuesCmd ) =
                    Page.Issues.load model.issuesPage

                ( digestsModel, digestsCmd ) =
                    Page.Digests.load model.digestsPage
            in
            ( { model | issuesPage = issuesModel, digestsPage = digestsModel }
            , Cmd.batch
                [ Cmd.map IssuesMsg issuesCmd
                , Cmd.map DigestsMsg digestsCmd
                ]
            )

        Route.Inputs ->
            let
                ( subModel, subCmd ) =
                    Page.Inputs.load model.inputsPage
            in
            ( { model | inputsPage = subModel }, Cmd.map InputsMsg subCmd )

        Route.Outputs ->
            let
                ( subModel, subCmd ) =
                    Page.Outputs.load model.outputsPage
            in
            ( { model | outputsPage = subModel }, Cmd.map OutputsMsg subCmd )

        Route.Issues ->
            let
                ( subModel, subCmd ) =
                    Page.Issues.load model.issuesPage
            in
            ( { model | issuesPage = subModel }, Cmd.map IssuesMsg subCmd )

        Route.Digests ->
            let
                ( subModel, subCmd ) =
                    Page.Digests.load model.digestsPage
            in
            ( { model | digestsPage = subModel }, Cmd.map DigestsMsg subCmd )

        Route.People ->
            let
                ( subModel, subCmd ) =
                    Page.People.load isAdmin model.peoplePage
            in
            ( { model | peoplePage = subModel }, Cmd.map PeopleMsg subCmd )

        Route.NotFound ->
            ( model, Cmd.none )



-- VIEW


view : Model -> Browser.Document Msg
view model =
    let
        appName =
            case model.bootstrap of
                RemoteData.Success bs ->
                    bs.appName

                _ ->
                    "GossipGirl"
    in
    { title = Route.title model.route ++ " · " ++ appName
    , body =
        [ case model.bootstrap of
            RemoteData.NotAsked ->
                div [ class "centered-loader" ] [ text "Loading GossipGirl…" ]

            RemoteData.Loading ->
                div [ class "centered-loader" ] [ text "Loading GossipGirl…" ]

            RemoteData.Failure err ->
                div [ class "auth-screen" ]
                    [ div [ class "auth-card" ]
                        [ div [ class "auth-masthead" ]
                            [ h1 [] [ text "GossipGirl" ]
                            , p [ class "muted" ] [ text "Unable to reach the server." ]
                            ]
                        , Ui.errorCard (Api.httpErrorToString err)
                        , button [ type_ "button", class "btn btn-primary btn-block", onClick (LoggedOut (Ok ())) ]
                            [ text "Retry" ]
                        ]
                    ]

            RemoteData.Success bs ->
                if bs.authenticated then
                    viewShell bs model

                else
                    viewSignIn bs model
        ]
    }


viewSignIn : Bootstrap -> Model -> Html Msg
viewSignIn bs model =
    let
        loginHref =
            if String.isEmpty bs.loginUrl then
                "/auth/login"

            else
                bs.loginUrl
    in
    div [ class "auth-screen" ]
        [ div [ class "auth-card" ]
            [ div [ class "auth-masthead" ]
                [ h1 [] [ text bs.appName ]
                , p [ class "muted" ] [ text "Self-hosted newsletter & editorial digest desk." ]
                ]
            , case model.authError of
                Just errMsg ->
                    Ui.errorCard errMsg

                Nothing ->
                    text ""
            , div [ class "auth-actions" ]
                [ a [ href loginHref, class "btn btn-primary btn-block" ]
                    [ text "Sign in with OIDC" ]
                , if bs.devMode then
                    button
                        [ type_ "button"
                        , class "btn btn-block"
                        , disabled model.authBusy
                        , onClick DevLogin
                        ]
                        [ text
                            (if model.authBusy then
                                "Signing in…"

                             else
                                "Continue with Dev Login"
                            )
                        ]

                  else
                    text ""
                ]
            , div [ class "sidebar-actions" ]
                [ button [ type_ "button", class "btn btn-sm", onClick CycleTheme ]
                    [ text (Ports.themeLabel model.theme) ]
                ]
            ]
        ]


viewShell : Bootstrap -> Model -> Html Msg
viewShell bs model =
    div [ class "app-shell" ]
        [ if model.drawerOpen then
            div [ class "drawer-backdrop", onClick CloseDrawer ] []

          else
            text ""
        , aside
            [ class
                (if model.drawerOpen then
                    "sidebar is-open"

                 else
                    "sidebar"
                )
            ]
            [ div [ class "brand" ]
                [ a [ Route.href Route.Dashboard, class "brand-name" ] [ text bs.appName ]
                , span [ class "brand-tag" ] [ text "Desk" ]
                ]
            , nav [ class "nav-list" ]
                [ navLink model.route Route.Dashboard "Dashboard"
                , navLink model.route Route.Inputs "Inputs"
                , navLink model.route Route.Outputs "Outputs"
                , navLink model.route Route.Issues "Issues"
                , navLink model.route Route.Digests "Digests"
                , navLink model.route Route.People "People"
                ]
            , div [ class "sidebar-footer" ]
                [ case bs.user of
                    Just u ->
                        div [ class "user-chip" ]
                            [ span [ class "user-chip-name" ]
                                [ text
                                    (if String.isEmpty u.name then
                                        u.email

                                     else
                                        u.name
                                    )
                                ]
                            , span [ class "user-chip-email" ] [ text u.email ]
                            , if u.isAdmin then
                                div [] [ Ui.permBadge "admin" ]

                              else
                                text ""
                            ]

                    Nothing ->
                        text ""
                , div [ class "sidebar-actions" ]
                    [ button [ type_ "button", class "btn btn-sm", onClick CycleTheme ]
                        [ text (Ports.themeLabel model.theme) ]
                    , button [ type_ "button", class "btn btn-sm", disabled model.authBusy, onClick Logout ]
                        [ text "Sign out" ]
                    ]
                ]
            ]
        , div [ class "workspace" ]
            [ header [ class "mobile-bar" ]
                [ button [ type_ "button", class "btn btn-sm", onClick ToggleDrawer ] [ text "Menu" ]
                , a [ Route.href Route.Dashboard, class "brand-name" ] [ text bs.appName ]
                , button [ type_ "button", class "btn btn-sm", onClick CycleTheme ]
                    [ text (Ports.themeLabel model.theme) ]
                ]
            , main_ [] [ viewActivePage bs model ]
            ]
        ]


navLink : Route -> Route -> String -> Html Msg
navLink current target label =
    a
        [ Route.href target
        , class
            (if current == target then
                "nav-link is-active"

             else
                "nav-link"
            )
        ]
        [ span [] [ text label ] ]


viewActivePage : Bootstrap -> Model -> Html Msg
viewActivePage bs model =
    case model.route of
        Route.Dashboard ->
            Page.Dashboard.view bs model.issuesPage.issues model.digestsPage.digests

        Route.Inputs ->
            Html.map InputsMsg (Page.Inputs.view model.inputsPage)

        Route.Outputs ->
            Html.map OutputsMsg (Page.Outputs.view model.outputsPage)

        Route.Issues ->
            Html.map IssuesMsg (Page.Issues.view bs model.issuesPage)

        Route.Digests ->
            Html.map DigestsMsg (Page.Digests.view model.digestsPage)

        Route.People ->
            Html.map PeopleMsg (Page.People.view bs model.peoplePage)

        Route.NotFound ->
            div [ class "page-wrap" ]
                [ Ui.pageHeader "Page Not Found" "The requested desk view does not exist." []
                , div [ class "card" ]
                    [ a [ Route.href Route.Dashboard, class "btn btn-primary" ] [ text "Back to Dashboard" ] ]
                ]
