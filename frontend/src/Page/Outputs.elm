module Page.Outputs exposing (Model, Msg, init, load, update, view)

{-| Subscriber Lists (multi-channel audiences) and Sender Accounts (Email, WhatsApp Cloud API, WhatsApp Channels).
-}

import Api
import Html exposing (Html, button, div, form, h2, h3, input, label, option, p, pre, select, span, table, tbody, td, text, th, thead, tr)
import Html.Attributes exposing (checked, class, disabled, placeholder, required, selected, type_, value)
import Html.Events exposing (onCheck, onClick, onInput, onSubmit)
import Http
import Ports
import RemoteData exposing (WebData)
import Types exposing (Bootstrap, ListBranding, OutputChannel, SenderAccount)
import Ui


type alias Model =
    { orgId : String
    , outputs : WebData (List OutputChannel)
    , accounts : WebData (List SenderAccount)
    , showForm : Bool
    , name : String
    , description : String
    , fromEmail : String
    , optin : String
    , saving : Bool
    , snippetOutputId : Maybe String
    , channelsOutputId : Maybe String
    , brandingOutputId : Maybe String
    , editBrandName : String
    , editLogoUrl : String
    , editAccentColor : String
    , editSiteUrl : String
    , editFooterText : String
    , savingBranding : Bool
    , copiedId : Maybe String
    , showAccountForm : Bool
    , acctName : String
    , acctChannel : String
    , acctProvider : String
    , acctAccountId : String
    , acctExternalId : String
    , acctDisplayAddress : String
    , acctWabaId : String
    , acctTemplateName : String
    , acctApiBase : String
    , acctSecret : String
    , savingAccount : Bool
    , feedback : Maybe ( String, String )
    }


type Msg
    = GotOutputs (Result Http.Error (List OutputChannel))
    | GotAccounts (Result Http.Error (List SenderAccount))
    | ToggleForm
    | SetName String
    | SetDescription String
    | SetFromEmail String
    | SetOptin String
    | SubmitCreate
    | CreatedOutput (Result Http.Error OutputChannel)
    | DeleteOutput String
    | DeletedOutput String (Result Http.Error ())
    | ToggleSnippet String
    | ToggleChannels String
    | ToggleBranding OutputChannel
    | SetEditBrandName String
    | SetEditLogoUrl String
    | SetEditAccentColor String
    | SetEditSiteUrl String
    | SetEditFooterText String
    | SaveBranding String
    | SavedBranding (Result Http.Error OutputChannel)
    | ToggleOutputAccount OutputChannel String
    | UpdatedOutputAccounts String (Result Http.Error (List SenderAccount))
    | CopySnippet String String
    | ToggleAccountForm
    | SetAcctName String
    | SetAcctChannel String
    | SetAcctProvider String
    | SetAcctAccountId String
    | SetAcctExternalId String
    | SetAcctDisplayAddress String
    | SetAcctWabaId String
    | SetAcctTemplateName String
    | SetAcctApiBase String
    | SetAcctSecret String
    | SubmitCreateAccount
    | CreatedAccount (Result Http.Error SenderAccount)
    | DeleteAccount String
    | DeletedAccount String (Result Http.Error ())
    | DismissFeedback


init : Model
init =
    { orgId = ""
    , outputs = RemoteData.NotAsked
    , accounts = RemoteData.NotAsked
    , showForm = False
    , name = ""
    , description = ""
    , fromEmail = "hello@example.com"
    , optin = "double"
    , saving = False
    , snippetOutputId = Nothing
    , channelsOutputId = Nothing
    , brandingOutputId = Nothing
    , editBrandName = ""
    , editLogoUrl = ""
    , editAccentColor = ""
    , editSiteUrl = ""
    , editFooterText = ""
    , savingBranding = False
    , copiedId = Nothing
    , showAccountForm = False
    , acctName = ""
    , acctChannel = "email"
    , acctProvider = "cloudflare_email"
    , acctAccountId = ""
    , acctExternalId = ""
    , acctDisplayAddress = ""
    , acctWabaId = ""
    , acctTemplateName = ""
    , acctApiBase = ""
    , acctSecret = ""
    , savingAccount = False
    , feedback = Nothing
    }


load : String -> Model -> ( Model, Cmd Msg )
load orgId model =
    ( { model | orgId = orgId, outputs = RemoteData.Loading, accounts = RemoteData.Loading }
    , Cmd.batch
        [ Api.getOutputs orgId GotOutputs
        , Api.getAccounts orgId GotAccounts
        ]
    )


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        GotOutputs result ->
            ( { model | outputs = RemoteData.fromResult result }, Cmd.none )

        GotAccounts result ->
            ( { model | accounts = RemoteData.fromResult result }, Cmd.none )

        ToggleForm ->
            ( { model | showForm = not model.showForm, feedback = Nothing }, Cmd.none )

        SetName v ->
            ( { model | name = v }, Cmd.none )

        SetDescription v ->
            ( { model | description = v }, Cmd.none )

        SetFromEmail v ->
            ( { model | fromEmail = v }, Cmd.none )

        SetOptin v ->
            ( { model | optin = v }, Cmd.none )

        SubmitCreate ->
            ( { model | saving = True, feedback = Nothing }
            , Api.createOutput
                { orgId = model.orgId
                , name = String.trim model.name
                , description = String.trim model.description
                , fromEmail = String.trim model.fromEmail
                , optin = model.optin
                }
                CreatedOutput
            )

        CreatedOutput (Ok created) ->
            ( { model
                | outputs = RemoteData.map (\xs -> created :: xs) model.outputs
                , saving = False
                , showForm = False
                , name = ""
                , description = ""
                , feedback = Just ( "alert-ok", "Subscriber list \"" ++ created.name ++ "\" created." )
              }
            , Api.getAccounts model.orgId GotAccounts
            )

        CreatedOutput (Err err) ->
            ( { model
                | saving = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        DeleteOutput id ->
            ( { model | feedback = Nothing }
            , Api.deleteOutput id (DeletedOutput id)
            )

        DeletedOutput id (Ok ()) ->
            ( { model
                | outputs = RemoteData.map (List.filter (\o -> o.id /= id)) model.outputs
                , snippetOutputId =
                    if model.snippetOutputId == Just id then
                        Nothing

                    else
                        model.snippetOutputId
                , channelsOutputId =
                    if model.channelsOutputId == Just id then
                        Nothing

                    else
                        model.channelsOutputId
                , feedback = Just ( "alert-ok", "Subscriber list deleted." )
              }
            , Cmd.none
            )

        DeletedOutput _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        ToggleSnippet id ->
            ( { model
                | snippetOutputId =
                    if model.snippetOutputId == Just id then
                        Nothing

                    else
                        Just id
                , copiedId = Nothing
              }
            , Cmd.none
            )

        ToggleChannels id ->
            ( { model
                | channelsOutputId =
                    if model.channelsOutputId == Just id then
                        Nothing

                    else
                        Just id
              }
            , Cmd.none
            )

        ToggleBranding output ->
            if model.brandingOutputId == Just output.id then
                ( { model | brandingOutputId = Nothing }, Cmd.none )

            else
                ( { model
                    | brandingOutputId = Just output.id
                    , editBrandName = output.branding.brandName
                    , editLogoUrl = output.branding.logoUrl
                    , editAccentColor = output.branding.accentColor
                    , editSiteUrl = output.branding.siteUrl
                    , editFooterText = output.branding.footerText
                  }
                , Cmd.none
                )

        SetEditBrandName v ->
            ( { model | editBrandName = v }, Cmd.none )

        SetEditLogoUrl v ->
            ( { model | editLogoUrl = v }, Cmd.none )

        SetEditAccentColor v ->
            ( { model | editAccentColor = v }, Cmd.none )

        SetEditSiteUrl v ->
            ( { model | editSiteUrl = v }, Cmd.none )

        SetEditFooterText v ->
            ( { model | editFooterText = v }, Cmd.none )

        SaveBranding outputId ->
            ( { model | savingBranding = True, feedback = Nothing }
            , Api.updateOutputBranding outputId
                { brandName = String.trim model.editBrandName
                , logoUrl = String.trim model.editLogoUrl
                , accentColor = String.trim model.editAccentColor
                , siteUrl = String.trim model.editSiteUrl
                , footerText = String.trim model.editFooterText
                }
                SavedBranding
            )

        SavedBranding (Ok updated) ->
            let
                replaceItem o =
                    if o.id == updated.id then
                        updated

                    else
                        o
            in
            ( { model
                | outputs = RemoteData.map (List.map replaceItem) model.outputs
                , savingBranding = False
                , brandingOutputId = Nothing
                , feedback = Just ( "alert-ok", "Updated branding for \"" ++ updated.name ++ "\"." )
              }
            , Cmd.none
            )

        SavedBranding (Err err) ->
            ( { model
                | savingBranding = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        ToggleOutputAccount output acctId ->
            let
                nextIds =
                    Ui.toggleMember acctId output.accountIds
            in
            ( { model | feedback = Nothing }
            , Api.setOutputAccounts output.id nextIds (UpdatedOutputAccounts output.id)
            )

        UpdatedOutputAccounts outputId (Ok accts) ->
            let
                acctIds =
                    List.map .id accts

                updateItem o =
                    if o.id == outputId then
                        { o | accounts = accts, accountIds = acctIds }

                    else
                        o
            in
            ( { model
                | outputs = RemoteData.map (List.map updateItem) model.outputs
                , feedback = Just ( "alert-ok", "Updated sender accounts for subscriber list." )
              }
            , Cmd.none
            )

        UpdatedOutputAccounts _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        CopySnippet id snippet ->
            ( { model | copiedId = Just id }
            , Ports.copyText snippet
            )

        ToggleAccountForm ->
            ( { model | showAccountForm = not model.showAccountForm, feedback = Nothing }, Cmd.none )

        SetAcctName v ->
            ( { model | acctName = v }, Cmd.none )

        SetAcctChannel v ->
            let
                defaultProv =
                    case v of
                        "whatsapp" ->
                            "whatsapp_cloud"

                        "whatsapp_channel" ->
                            "whatsapp_channel"

                        _ ->
                            "cloudflare_email"
            in
            ( { model | acctChannel = v, acctProvider = defaultProv }, Cmd.none )

        SetAcctProvider v ->
            ( { model | acctProvider = v }, Cmd.none )

        SetAcctAccountId v ->
            ( { model | acctAccountId = v }, Cmd.none )

        SetAcctExternalId v ->
            ( { model | acctExternalId = v }, Cmd.none )

        SetAcctDisplayAddress v ->
            ( { model | acctDisplayAddress = v }, Cmd.none )

        SetAcctWabaId v ->
            ( { model | acctWabaId = v }, Cmd.none )

        SetAcctTemplateName v ->
            ( { model | acctTemplateName = v }, Cmd.none )

        SetAcctApiBase v ->
            ( { model | acctApiBase = v }, Cmd.none )

        SetAcctSecret v ->
            ( { model | acctSecret = v }, Cmd.none )

        SubmitCreateAccount ->
            ( { model | savingAccount = True, feedback = Nothing }
            , Api.createAccount
                { orgId = model.orgId
                , name = String.trim model.acctName
                , channel = model.acctChannel
                , provider = model.acctProvider
                , accountId = String.trim model.acctAccountId
                , externalId = String.trim model.acctExternalId
                , displayAddress = String.trim model.acctDisplayAddress
                , wabaId = String.trim model.acctWabaId
                , templateName = String.trim model.acctTemplateName
                , apiBase = String.trim model.acctApiBase
                , secret = String.trim model.acctSecret
                }
                CreatedAccount
            )

        CreatedAccount (Ok created) ->
            ( { model
                | accounts = RemoteData.map (\xs -> created :: xs) model.accounts
                , savingAccount = False
                , showAccountForm = False
                , acctName = ""
                , acctAccountId = ""
                , acctExternalId = ""
                , acctDisplayAddress = ""
                , acctWabaId = ""
                , acctTemplateName = ""
                , acctApiBase = ""
                , acctSecret = ""
                , feedback = Just ( "alert-ok", "Sender account \"" ++ created.name ++ "\" added." )
              }
            , Cmd.none
            )

        CreatedAccount (Err err) ->
            ( { model
                | savingAccount = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        DeleteAccount id ->
            ( { model | feedback = Nothing }
            , Api.deleteAccount id (DeletedAccount id)
            )

        DeletedAccount id (Ok ()) ->
            ( { model
                | accounts = RemoteData.map (List.filter (\a -> a.id /= id)) model.accounts
                , feedback = Just ( "alert-ok", "Sender account deleted." )
              }
            , Api.getOutputs model.orgId GotOutputs
            )

        DeletedAccount _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        DismissFeedback ->
            ( { model | feedback = Nothing }, Cmd.none )


channelLabel : String -> String
channelLabel ch =
    case ch of
        "email" ->
            "Email"

        "whatsapp" ->
            "WhatsApp Cloud API"

        "whatsapp_channel" ->
            "WhatsApp Channel"

        other ->
            other


embedSnippet : OutputChannel -> String
embedSnippet output =
    String.join "\n"
        [ "<form data-site-signup>"
        , "  <input type=\"email\" name=\"email\" required placeholder=\"you@example.com\" />"
        , "  <input type=\"hidden\" name=\"l\" value=\"" ++ output.id ++ "\" />"
        , "  <div data-signup-challenge></div>"
        , "  <button type=\"submit\">Subscribe</button>"
        , "  <p data-signup-status aria-live=\"polite\"></p>"
        , "</form>"
        , "<script src=\"https://news.example.com/site-signup.js\" defer></script>"
        ]


view : Bootstrap -> Model -> Html Msg
view bootstrap model =
    let
        isAdmin =
            bootstrap.user |> Maybe.map .isAdmin |> Maybe.withDefault False

        allAccounts =
            RemoteData.withDefault [] model.accounts
    in
    div [ class "page-wrap" ]
        [ Ui.pageHeader
            "Subscriber Lists"
            (if bootstrap.whatsappEnabled then
                "Each subscriber list holds the people you can reach across Email, WhatsApp Cloud API, and WhatsApp Channels."

             else
                "Each subscriber list holds the people you can reach, its sender accounts, and its signup form."
            )
            (if isAdmin then
                [ button [ type_ "button", class "btn btn-primary", onClick ToggleForm ]
                    [ text
                        (if model.showForm then
                            "Cancel"

                         else
                            "New Subscriber List"
                        )
                    ]
                ]

             else
                []
            )
        , case model.feedback of
            Just ( variant, message ) ->
                Ui.alertBanner variant message (Just DismissFeedback)

            Nothing ->
                text ""
        , if isAdmin && model.showForm then
            viewCreateForm model

          else
            text ""
        , viewOutputsTable isAdmin allAccounts model
        , if isAdmin then
            viewAccountsSection bootstrap.whatsappEnabled model

          else
            text ""
        ]


viewCreateForm : Model -> Html Msg
viewCreateForm model =
    div [ class "card" ]
        [ h2 [] [ text "New Subscriber List" ]
        , form [ onSubmit SubmitCreate ]
            [ div [ class "form-grid" ]
                [ div [ class "field" ]
                    [ label [] [ text "List Name" ]
                    , input [ class "input", type_ "text", required True, placeholder "Weekly News", value model.name, onInput SetName ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Default From Email" ]
                    , input [ class "input", type_ "email", required True, placeholder "hello@example.com", value model.fromEmail, onInput SetFromEmail ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Opt-in Mode" ]
                    , select [ class "select", onInput SetOptin ]
                        [ option [ value "double", selected (model.optin == "double") ] [ text "Double opt-in (recommended)" ]
                        , option [ value "single", selected (model.optin == "single") ] [ text "Single opt-in" ]
                        ]
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Description" ]
                    , input [ class "input", type_ "text", placeholder "Weekly news and events", value model.description, onInput SetDescription ] []
                    ]
                ]
            , div [ class "form-actions" ]
                [ button [ type_ "button", class "btn", onClick ToggleForm ] [ text "Cancel" ]
                , button [ type_ "submit", class "btn btn-primary", disabled model.saving ]
                    [ text
                        (if model.saving then
                            "Creating…"

                         else
                            "Create Subscriber List"
                        )
                    ]
                ]
            ]
        ]


viewOutputsTable : Bool -> List SenderAccount -> Model -> Html Msg
viewOutputsTable isAdmin allAccounts model =
    case model.outputs of
        RemoteData.NotAsked ->
            Ui.loadingCard "Loading subscriber lists…"

        RemoteData.Loading ->
            Ui.loadingCard "Loading subscriber lists…"

        RemoteData.Failure err ->
            Ui.errorCard (Api.httpErrorToString err)

        RemoteData.Success outputs ->
            div [ class "card" ]
                [ if List.isEmpty outputs then
                    Ui.emptyState "Create a subscriber list to collect subscribers and send campaigns."

                  else
                    div [ class "table-wrap" ]
                        [ table []
                            [ thead []
                                [ tr []
                                    [ th [] [ text "Subscriber List" ]
                                    , th [] [ text "Channels" ]
                                    , th [] [ text "Opt-in" ]
                                    , th [] [ text "Subscribers" ]
                                    , th [] [ text "Actions" ]
                                    ]
                                ]
                            , tbody [] (List.concatMap (viewOutputRows isAdmin allAccounts model) outputs)
                            ]
                        ]
                ]


viewOutputRows : Bool -> List SenderAccount -> Model -> OutputChannel -> List (Html Msg)
viewOutputRows isAdmin allAccounts model item =
    let
        isOpen =
            model.snippetOutputId == Just item.id

        isChannelsOpen =
            model.channelsOutputId == Just item.id

        isBrandingOpen =
            model.brandingOutputId == Just item.id

        snippet =
            embedSnippet item

        isCopied =
            model.copiedId == Just item.id
    in
    tr []
        [ td []
            [ div []
                [ text item.name
                , if String.isEmpty item.slug then
                    text ""

                  else
                    span [ class "mono small muted", Html.Attributes.style "margin-left" "8px" ] [ text item.slug ]
                ]
            , if String.isEmpty item.description then
                text ""

              else
                p [ class "muted small" ] [ text item.description ]
            ]
        , td []
            [ if List.isEmpty item.accounts then
                span [ class "mono small muted" ] [ text item.fromEmail ]

              else
                div [ class "row-actions" ]
                    (List.map
                        (\a -> Ui.badge "badge-ok" (channelLabel a.channel ++ " · " ++ a.displayAddress))
                        item.accounts
                    )
            ]
        , td [] [ Ui.badge "" item.optin ]
        , td [] [ span [ class "mono" ] [ text (item.subscriberCount |> Maybe.map String.fromInt |> Maybe.withDefault "—") ] ]
        , td []
            [ div [ class "row-actions" ]
                [ if isAdmin then
                    button [ type_ "button", class "btn btn-sm", onClick (ToggleChannels item.id) ]
                        [ text
                            (if isChannelsOpen then
                                "Hide Channels"

                             else
                                "Channels"
                            )
                        ]

                  else
                    text ""
                , if isAdmin then
                    button [ type_ "button", class "btn btn-sm", onClick (ToggleBranding item) ]
                        [ text
                            (if isBrandingOpen then
                                "Hide Branding"

                             else
                                "Branding"
                            )
                        ]

                  else
                    text ""
                , button [ type_ "button", class "btn btn-sm", onClick (ToggleSnippet item.id) ]
                    [ text
                        (if isOpen then
                            "Hide Embed"

                         else
                            "Embed HTML"
                        )
                    ]
                , if isAdmin then
                    button [ type_ "button", class "btn btn-sm btn-danger", onClick (DeleteOutput item.id) ] [ text "Delete" ]

                  else
                    text ""
                ]
            ]
        ]
        :: (if isAdmin && isChannelsOpen then
                [ tr []
                    [ td [ Html.Attributes.colspan 5 ]
                        [ div [ class "preview-panel" ]
                            [ h3 [] [ text ("Delivery channels for " ++ item.name) ]
                            , if List.isEmpty allAccounts then
                                p [ class "muted small" ] [ text "Add a Sender Account below (Email, WhatsApp Cloud API, or WhatsApp Channel) to attach it here." ]

                              else
                                div [ class "check-group" ]
                                    (List.map
                                        (\acct ->
                                            label [ class "check-label" ]
                                                [ input
                                                    [ type_ "checkbox"
                                                    , checked (List.member acct.id item.accountIds)
                                                    , onCheck (\_ -> ToggleOutputAccount item acct.id)
                                                    ]
                                                    []
                                                , span [] [ text (acct.name ++ " (" ++ channelLabel acct.channel ++ " · " ++ acct.displayAddress ++ ")") ]
                                                ]
                                        )
                                        allAccounts
                                    )
                            ]
                        ]
                    ]
                ]

            else
                []
           )
        ++ (if isAdmin && isBrandingOpen then
                [ tr []
                    [ td [ Html.Attributes.colspan 5 ]
                        [ div [ class "preview-panel" ]
                            [ h3 [] [ text ("Email branding for " ++ item.name) ]
                            , form [ onSubmit (SaveBranding item.id) ]
                                [ div [ class "form-grid" ]
                                    [ div [ class "field" ]
                                        [ label [] [ text "Brand Name" ]
                                        , input [ class "input", type_ "text", placeholder "Lila Arts Centre", value model.editBrandName, onInput SetEditBrandName ] []
                                        ]
                                    , div [ class "field" ]
                                        [ label [] [ text "Accent Color (hex)" ]
                                        , input [ class "input", type_ "text", placeholder "#b83b2a", value model.editAccentColor, onInput SetEditAccentColor ] []
                                        ]
                                    , div [ class "field" ]
                                        [ label [] [ text "Logo URL (optional)" ]
                                        , input [ class "input", type_ "url", placeholder "https://example.com/logo.png", value model.editLogoUrl, onInput SetEditLogoUrl ] []
                                        ]
                                    , div [ class "field" ]
                                        [ label [] [ text "Site URL (optional)" ]
                                        , input [ class "input", type_ "url", placeholder "https://example.com", value model.editSiteUrl, onInput SetEditSiteUrl ] []
                                        ]
                                    , div [ class "field field-full" ]
                                        [ label [] [ text "Footer Text (optional)" ]
                                        , input [ class "input", type_ "text", placeholder "Address or note shown above Manage/Unsubscribe links", value model.editFooterText, onInput SetEditFooterText ] []
                                        ]
                                    ]
                                , div [ class "form-actions" ]
                                    [ button [ type_ "button", class "btn btn-sm", onClick (ToggleBranding item) ] [ text "Cancel" ]
                                    , button [ type_ "submit", class "btn btn-sm btn-primary", disabled model.savingBranding ]
                                        [ text
                                            (if model.savingBranding then
                                                "Saving…"

                                             else
                                                "Save Branding"
                                            )
                                        ]
                                    ]
                                ]
                            ]
                        ]
                    ]
                ]

            else
                []
           )
        ++ (if isOpen then
                [ tr []
                    [ td [ Html.Attributes.colspan 5 ]
                        [ div [ class "preview-panel" ]
                            [ div [ class "card-header" ]
                                [ span [ class "small muted" ] [ text "Replace https://news.example.com with your GossipGirl URL before adding this form to your site." ]
                                , button [ type_ "button", class "btn btn-sm btn-primary", onClick (CopySnippet item.id snippet) ]
                                    [ text
                                        (if isCopied then
                                            "Copied!"

                                         else
                                            "Copy Snippet"
                                        )
                                    ]
                                ]
                            , pre [ class "code-box" ] [ text snippet ]
                            ]
                        ]
                    ]
                ]

            else
                []
           )


viewAccountsSection : Bool -> Model -> Html Msg
viewAccountsSection whatsappEnabled model =
    div [ class "card", Html.Attributes.style "margin-top" "20px" ]
        [ div [ class "card-header" ]
            [ div []
                [ h2 [] [ text "Sender Accounts" ]
                , p [ class "muted small" ]
                    [ text
                        (if whatsappEnabled then
                            "Configure Email, WhatsApp Cloud API, and WhatsApp Channel accounts, then attach them to any Subscriber List."

                         else
                            "Configure Email sender accounts and attach them to any Subscriber List."
                        )
                    ]
                ]
            , button [ type_ "button", class "btn btn-primary", onClick ToggleAccountForm ]
                [ text
                    (if model.showAccountForm then
                        "Cancel"

                     else
                        "Add Sender Account"
                    )
                ]
            ]
        , if model.showAccountForm then
            viewAccountForm whatsappEnabled model

          else
            text ""
        , case model.accounts of
            RemoteData.NotAsked ->
                text ""

            RemoteData.Loading ->
                p [ class "muted small" ] [ text "Loading sender accounts…" ]

            RemoteData.Failure err ->
                Ui.errorCard (Api.httpErrorToString err)

            RemoteData.Success accts ->
                if List.isEmpty accts then
                    Ui.emptyState "No sender accounts yet."

                else
                    div [ class "table-wrap" ]
                        [ table []
                            [ thead []
                                [ tr []
                                    [ th [] [ text "Name" ]
                                    , th [] [ text "Channel" ]
                                    , th [] [ text "Address / ID" ]
                                    , th [] [ text "Mode" ]
                                    , th [] [ text "Actions" ]
                                    ]
                                ]
                            , tbody []
                                (List.map
                                    (\a ->
                                        tr []
                                            [ td [] [ text a.name ]
                                            , td []
                                                [ Ui.badge ""
                                                    (if a.provider == "cloudflare_api" then
                                                        "Email (CF API)"

                                                     else
                                                        channelLabel a.channel
                                                    )
                                                ]
                                            , td [ class "mono small" ]
                                                [ text
                                                    (if String.isEmpty a.displayAddress then
                                                        a.externalId

                                                     else
                                                        a.displayAddress
                                                    )
                                                ]
                                            , td [] [ Ui.badge "" a.deliveryMode ]
                                            , td []
                                                [ button [ type_ "button", class "btn btn-sm btn-danger", onClick (DeleteAccount a.id) ] [ text "Delete" ] ]
                                            ]
                                    )
                                    accts
                                )
                            ]
                        ]
        ]


viewAccountForm : Bool -> Model -> Html Msg
viewAccountForm whatsappEnabled model =
    form [ onSubmit SubmitCreateAccount, Html.Attributes.style "margin-bottom" "16px" ]
        [ div [ class "form-grid" ]
            [ div [ class "field" ]
                [ label [] [ text "Account Name" ]
                , input [ class "input", type_ "text", required True, placeholder "Newsletter Sender", value model.acctName, onInput SetAcctName ] []
                ]
            , div [ class "field" ]
                [ label [] [ text "Channel" ]
                , select [ class "select", onInput SetAcctChannel ]
                    (option [ value "email", selected (model.acctChannel == "email") ] [ text "Email (Cloudflare Email Service)" ]
                        :: (if whatsappEnabled then
                                [ option [ value "whatsapp", selected (model.acctChannel == "whatsapp") ] [ text "WhatsApp Cloud API (1:1 subscribers)" ]
                                , option [ value "whatsapp_channel", selected (model.acctChannel == "whatsapp_channel") ] [ text "WhatsApp Channel (broadcast)" ]
                                ]

                            else
                                []
                           )
                    )
                ]
            , div [ class "field" ]
                [ label []
                    [ text
                        (case model.acctChannel of
                            "email" ->
                                "From Email"

                            "whatsapp" ->
                                "Display Phone Number"

                            _ ->
                                "Channel Name / Invite URL"
                        )
                    ]
                , input
                    [ class "input"
                    , type_ "text"
                    , required (model.acctChannel == "email")
                    , placeholder
                        (case model.acctChannel of
                            "email" ->
                                "news@example.com"

                            "whatsapp" ->
                                "+91 98765 43210"

                            _ ->
                                "Events Updates Channel"
                        )
                    , value model.acctDisplayAddress
                    , onInput SetAcctDisplayAddress
                    ]
                    []
                ]
            , if model.acctChannel == "email" then
                div [ class "field" ]
                    [ label [] [ text "Email Transport" ]
                    , select [ class "select", onInput SetAcctProvider ]
                        [ option [ value "cloudflare_email", selected (model.acctProvider /= "cloudflare_api") ] [ text "Built-in Cloudflare Email Binding" ]
                        , option [ value "cloudflare_api", selected (model.acctProvider == "cloudflare_api") ] [ text "BYO Cloudflare Account (Email Sending API)" ]
                        ]
                    ]

              else
                text ""
            , if model.acctChannel == "email" && model.acctProvider == "cloudflare_api" then
                div [ class "field" ]
                    [ label [] [ text "Cloudflare Account ID" ]
                    , input [ class "input", type_ "text", required True, placeholder "32-char Cloudflare Account ID", value model.acctAccountId, onInput SetAcctAccountId ] []
                    ]

              else
                text ""
            , if model.acctChannel == "email" && model.acctProvider == "cloudflare_api" then
                div [ class "field" ]
                    [ label [] [ text "Cloudflare API Token (Email Sending Write, encrypted)" ]
                    , input [ class "input", type_ "password", required True, placeholder "Cloudflare scoped API token", value model.acctSecret, onInput SetAcctSecret ] []
                    ]

              else
                text ""
            , if model.acctChannel /= "email" then
                div [ class "field" ]
                    [ label []
                        [ text
                            (if model.acctChannel == "whatsapp" then
                                "Meta Phone Number ID"

                             else
                                "WhatsApp Channel ID"
                            )
                        ]
                    , input [ class "input", type_ "text", required True, placeholder "123456789012345", value model.acctExternalId, onInput SetAcctExternalId ] []
                    ]

              else
                text ""
            , if model.acctChannel == "whatsapp" then
                div [ class "field" ]
                    [ label [] [ text "WABA ID (optional)" ]
                    , input [ class "input", type_ "text", placeholder "WhatsApp Business Account ID", value model.acctWabaId, onInput SetAcctWabaId ] []
                    ]

              else
                text ""
            , if model.acctChannel == "whatsapp" then
                div [ class "field" ]
                    [ label [] [ text "Default Template Name (optional)" ]
                    , input [ class "input", type_ "text", placeholder "weekly_digest", value model.acctTemplateName, onInput SetAcctTemplateName ] []
                    ]

              else
                text ""
            , if model.acctChannel == "whatsapp_channel" then
                div [ class "field" ]
                    [ label [] [ text "Channel API Base URL" ]
                    , input [ class "input", type_ "url", placeholder "https://wa-gateway.example.com/api", value model.acctApiBase, onInput SetAcctApiBase ] []
                    ]

              else
                text ""
            , if model.acctChannel /= "email" then
                div [ class "field" ]
                    [ label [] [ text "Access Token (encrypted; optional if platform token is set)" ]
                    , input [ class "input", type_ "password", placeholder "EAA...", value model.acctSecret, onInput SetAcctSecret ] []
                    ]

              else
                text ""
            ]
        , div [ class "form-actions" ]
            [ button [ type_ "button", class "btn", onClick ToggleAccountForm ] [ text "Cancel" ]
            , button [ type_ "submit", class "btn btn-primary", disabled model.savingAccount ]
                [ text
                    (if model.savingAccount then
                        "Saving…"

                     else
                        "Save Account"
                    )
                ]
            ]
        ]
